//! `organize_chats`: sorts chats into folders — zWork Projects — with the
//! current model in the loop.
//!
//! The model calls `organize_chats` with `action: "list"` to see every chat
//! (id, title, preview, current folder) and the existing folders, decides on a
//! tidy grouping, then calls it again with `action: "apply"` and a plan of
//! folders + chat ids. This module validates the plan, creates missing
//! Projects, moves chats (`chat.project_id`) and keeps each project's
//! `chat_ids` list in sync. The built-in `/sort-my-chats` command is a prompt
//! that walks the model through exactly this loop.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde_json::{json, Value};

pub const TOOL_NAME: &str = "organize_chats";

pub fn schema() -> Value {
    json!({
        "name": TOOL_NAME,
        "description": "Sort the user's chats into folders (zWork Projects shown as a folder tree in the sidebar, chats nested under folders) using the current model's judgement. \
Call with action='list' first to get all chats (id, title, preview, current folder) and existing folders. Then call \
action='apply' with folders: [{ name, description?, existing_id?, chat_ids: [chat ids] }] and optional \
unfiled_chat_ids for chats that should have no folder. Existing folders can be reused by existing_id or by matching name. \
Chats keep their history; only their folder changes. Reply briefly after applying.",
        "parameters": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["list", "apply"], "description": "'list' returns chats + current folders; 'apply' applies a sorting plan." },
                "folders": {
                    "type": "array",
                    "description": "For apply: folders to place chats in.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": { "type": "string", "description": "Folder name (Title Case, short)." },
                            "description": { "type": "string", "description": "One short sentence about what belongs here (optional)." },
                            "existing_id": { "type": "string", "description": "Reuse this existing folder id instead of creating a new folder (optional)." },
                            "chat_ids": { "type": "array", "items": { "type": "string" }, "description": "Chat ids assigned to this folder (must come from action='list')." }
                        },
                        "required": ["name", "chat_ids"]
                    }
                },
                "unfiled_chat_ids": { "type": "array", "items": { "type": "string" }, "description": "For apply: chats that should have no folder (clears an existing folder)." }
            },
            "required": ["action"]
        }
    })
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn clean_folder_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { ' ' } else { c })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.trim_matches('.').trim().chars().take(48).collect::<String>()
}

fn preview_of(v: &Value) -> String {
    let text = v.get("preview").and_then(Value::as_str).unwrap_or("");
    let text = if text.trim().is_empty() {
        v.get("title").and_then(Value::as_str).unwrap_or("")
    } else {
        text
    };
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(140).collect()
}

/// User chats that can be filed (automation runs stay where they are).
fn eligible_chats() -> Vec<Value> {
    chatstore_list().into_iter().filter(|c| c.get("kind").and_then(Value::as_str) != Some("automation")).collect()
}

fn chatstore_list() -> Vec<Value> {
    crate::chatstore::list_all()
}

#[derive(Clone)]
struct ProjectMeta {
    dir: PathBuf,
    id: String,
    name: String,
    meta: Value,
}

fn load_projects() -> Vec<ProjectMeta> {
    let dir = crate::paths::projects_dir();
    let mut out: Vec<ProjectMeta> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let meta_path = path.join("project.json");
            let Ok(text) = std::fs::read_to_string(&meta_path) else { continue };
            let Ok(meta) = serde_json::from_str::<Value>(&text) else { continue };
            let id = meta.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            if id.is_empty() {
                continue;
            }
            let name = meta.get("name").and_then(Value::as_str).unwrap_or("Project").to_string();
            out.push(ProjectMeta { dir: path, id, name, meta });
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

fn list_snapshot() -> Result<String, String> {
    let projects = load_projects();
    let mut folder_names: HashMap<String, String> = HashMap::new();
    for p in &projects {
        folder_names.insert(p.id.clone(), p.name.clone());
    }
    let chats = eligible_chats();
    let mut by_project: HashMap<String, usize> = HashMap::new();
    for c in &chats {
        if let Some(pid) = c.get("project_id").and_then(Value::as_str).filter(|p| !p.is_empty()) {
            *by_project.entry(pid.to_string()).or_default() += 1;
        }
    }
    let folders: Vec<Value> = projects
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "description": p.meta.get("description").and_then(Value::as_str).unwrap_or(""),
                "chat_count": by_project.get(&p.id).copied().unwrap_or(0),
            })
        })
        .collect();
    let chat_rows: Vec<Value> = chats
        .iter()
        .map(|c| {
            let pid = c.get("project_id").and_then(Value::as_str).unwrap_or("");
            json!({
                "id": c.get("id").cloned().unwrap_or(Value::Null),
                "title": c.get("title").and_then(Value::as_str).unwrap_or("New chat"),
                "preview": preview_of(c),
                "current_folder": folder_names.get(pid).cloned().unwrap_or_default(),
                "message_count": c.get("message_count").cloned().unwrap_or(json!(0)),
            })
        })
        .collect();
    let snapshot = json!({
        "folders": folders,
        "chats": chat_rows,
        "note": "Chats are listed newest first. Use folder ids from `folders` via existing_id (or reuse a name) to keep an existing folder; omit existing_id to create a new folder. Every chat id in the plan must come from `chats`."
    });
    serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())
}

struct PlannedFolder {
    /// Existing project index or None for a new folder.
    existing: Option<usize>,
    name: String,
    description: String,
    chat_ids: Vec<String>,
}

fn apply_plan(params: &Value) -> Result<String, String> {
    let chats = eligible_chats();
    let chat_titles: HashMap<String, String> = chats
        .iter()
        .filter_map(|c| {
            c.get("id")
                .and_then(Value::as_str)
                .map(|id| (id.to_string(), c.get("title").and_then(Value::as_str).unwrap_or("New chat").to_string()))
        })
        .collect();
    let projects = load_projects();
    let Some(raw_folders) = params.get("folders").and_then(Value::as_array) else {
        return Err("folders is required for action='apply': an array of { name, description?, existing_id?, chat_ids }.".into());
    };
    if raw_folders.is_empty() && params.get("unfiled_chat_ids").and_then(Value::as_array).is_none() {
        return Err("Nothing to apply: give at least one folder with chat_ids (from action='list').".into());
    }

    let mut seen_chat: HashMap<String, String> = HashMap::new(); // chat id -> folder name
    let mut seen_projects: HashSet<usize> = HashSet::new();
    let mut planned: Vec<PlannedFolder> = Vec::new();

    for (fi, raw) in raw_folders.iter().enumerate() {
        let obj = raw.as_object().ok_or_else(|| format!("folders[{fi}] must be an object."))?;
        let raw_name = obj.get("name").and_then(Value::as_str).unwrap_or("");
        let existing_id = obj.get("existing_id").and_then(Value::as_str).unwrap_or("").trim();
        let mut existing: Option<usize> = None;
        if !existing_id.is_empty() {
            existing = projects.iter().position(|p| p.id == existing_id);
            if existing.is_none() {
                return Err(format!("folders[{fi}].existing_id \"{existing_id}\" is not a folder from action='list'. Omit existing_id to create a new folder."));
            }
        }
        let cleaned_name = clean_folder_name(raw_name);
        if existing.is_none() && !cleaned_name.is_empty() {
            existing = projects.iter().position(|p| p.name.eq_ignore_ascii_case(&cleaned_name));
        }
        let name = if !cleaned_name.is_empty() {
            cleaned_name
        } else if let Some(i) = existing {
            projects[i].name.clone()
        } else {
            return Err(format!("folders[{fi}].name is required for a new folder (short Title Case name)."));
        };
        if let Some(i) = existing {
            if !seen_projects.insert(i) {
                return Err(format!("Folder \"{}\" appears more than once in the plan. Combine its chat_ids into one entry.", projects[i].name));
            }
        }
        let description = obj
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(|d| d.chars().take(200).collect::<String>())
            .unwrap_or_else(|| existing.map(|i| projects[i].meta.get("description").and_then(Value::as_str).unwrap_or("").to_string()).unwrap_or_default());
        let ids = obj.get("chat_ids").and_then(Value::as_array).ok_or_else(|| {
            format!("folders[{fi}].chat_ids must be an array of chat ids from action='list' (empty array is allowed).")
        })?;
        let mut chat_ids: Vec<String> = Vec::new();
        for (ci, id) in ids.iter().enumerate() {
            let Some(id) = id.as_str() else {
                return Err(format!("folders[{fi}].chat_ids[{ci}] must be a string."));
            };
            if !chat_titles.contains_key(id) {
                return Err(format!("folders[{fi}].chat_ids[{ci}] \"{id}\" is not a chat id from action='list'. Do not invent ids; call action='list' again if unsure."));
            }
            if let Some(prev) = seen_chat.get(id) {
                if prev != &name {
                    return Err(format!("Chat \"{}\" ({id}) is assigned to both \"{prev}\" and \"{name}\". Give each chat a single folder.", chat_titles.get(id).cloned().unwrap_or_default()));
                }
                continue;
            }
            seen_chat.insert(id.to_string(), name.clone());
            chat_ids.push(id.to_string());
        }
        planned.push(PlannedFolder { existing, name, description, chat_ids });
    }

    let mut unfiled: Vec<String> = Vec::new();
    let mut unfiled_seen: HashSet<String> = HashSet::new();
    if let Some(raw) = params.get("unfiled_chat_ids") {
        let arr = raw.as_array().ok_or_else(|| "unfiled_chat_ids must be an array of chat ids.".to_string())?;
        for (i, id) in arr.iter().enumerate() {
            let Some(id) = id.as_str() else {
                return Err(format!("unfiled_chat_ids[{i}] must be a string."));
            };
            if !chat_titles.contains_key(id) {
                return Err(format!("unfiled_chat_ids[{i}] \"{id}\" is not a chat id from action='list'."));
            }
            if let Some(prev) = seen_chat.get(id) {
                return Err(format!("Chat \"{}\" ({id}) is in folder \"{prev}\" and also in unfiled_chat_ids. Pick one.", chat_titles.get(id).cloned().unwrap_or_default()));
            }
            if unfiled_seen.insert(id.to_string()) {
                unfiled.push(id.to_string());
            }
        }
    }

    // The whole plan is valid. Now create missing folders and apply moves.
    let now = now_ms();
    let mut project_ids: Vec<String> = projects.iter().map(|p| p.id.clone()).collect();
    let mut created: Vec<String> = Vec::new();
    let mut reused: Vec<String> = Vec::new();
    let mut resolved_ids: Vec<String> = Vec::with_capacity(planned.len());
    let mut new_projects: Vec<ProjectMeta> = Vec::new();

    for folder in &planned {
        if let Some(i) = folder.existing {
            resolved_ids.push(projects[i].id.clone());
            reused.push(projects[i].name.clone());
            continue;
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let folder_path = crate::server::default_project_folder(&folder.name);
        if let Err(e) = std::fs::create_dir_all(&folder_path) {
            return Err(format!("Couldn't make the folder for \"{}\": {e}", folder.name));
        }
        let meta = json!({
            "id": id,
            "name": folder.name,
            "description": folder.description,
            "icon": "",
            "created_at": now,
            "updated_at": now,
            "chat_ids": [],
            "folder": folder_path.to_string_lossy(),
        });
        let dir = crate::paths::project_dir(&id);
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = crate::paths::replace_file(&dir.join("project.json"), serde_json::to_string_pretty(&meta).unwrap_or_default().as_bytes()) {
            return Err(format!("Couldn't save the new folder \"{}\": {e}", folder.name));
        }
        created.push(folder.name.clone());
        resolved_ids.push(id.clone());
        project_ids.push(id.clone());
        new_projects.push(ProjectMeta { dir, id, name: folder.name.clone(), meta });
    }

    let mut moved = 0usize;
    for (folder, pid) in planned.iter().zip(resolved_ids.iter()) {
        for chat_id in &folder.chat_ids {
            if crate::chatstore::set_project(chat_id, pid).is_some() {
                moved += 1;
            }
        }
    }
    let mut cleared = 0usize;
    for chat_id in &unfiled {
        if crate::chatstore::set_project(chat_id, "").is_some() {
            cleared += 1;
        }
    }

    // Keep every project's chat_ids list in sync with the moved chats.
    let after = chatstore_list();
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut ids_by_project: HashMap<String, Vec<String>> = HashMap::new();
    for c in &after {
        let pid = c.get("project_id").and_then(Value::as_str).unwrap_or("");
        if pid.is_empty() {
            continue;
        }
        *counts.entry(pid.to_string()).or_default() += 1;
        if let Some(cid) = c.get("id").and_then(Value::as_str) {
            ids_by_project.entry(pid.to_string()).or_default().push(cid.to_string());
        }
    }
    let mut all_projects = load_projects();
    for np in new_projects {
        all_projects.push(np);
    }
    for p in &mut all_projects {
        if !project_ids.contains(&p.id) {
            continue;
        }
        let ids = ids_by_project.get(&p.id).cloned().unwrap_or_default();
        if p.meta.get("chat_ids").and_then(Value::as_array).map(|a| a.len()) != Some(ids.len()) {
            p.meta["chat_ids"] = json!(ids);
            p.meta["updated_at"] = json!(now);
            let _ = crate::paths::replace_file(&p.dir.join("project.json"), serde_json::to_string_pretty(&p.meta).unwrap_or_default().as_bytes());
        }
    }

    let mut lines: Vec<String> = Vec::new();
    for (folder, pid) in planned.iter().zip(resolved_ids.iter()) {
        let count = counts.get(pid).copied().unwrap_or(0);
        lines.push(format!("- {}: {} chat{}", folder.name, count, if count == 1 { "" } else { "s" }));
    }
    let total_folders = planned.len();
    let mut summary = format!(
        "Sorted {moved} chat{} into {total_folders} folder{}: {}. ",
        if moved == 1 { "" } else { "s" },
        if total_folders == 1 { "" } else { "s" },
        lines.join("; ")
    );
    if !created.is_empty() {
        summary.push_str(&format!("Created folders: {}. ", created.join(", ")));
    }
    if !reused.is_empty() {
        summary.push_str(&format!("Reused existing folders: {}. ", reused.join(", ")));
    }
    if cleared > 0 {
        summary.push_str(&format!("{cleared} chat{} left without a folder. ", if cleared == 1 { " was" } else { "s were" }));
    }
    summary.push_str("Tell the user the folder names and counts in a couple of short lines; no need to list every chat.");
    Ok(summary)
}

pub fn execute(params: Value) -> Result<String, String> {
    let action = params.get("action").and_then(Value::as_str).unwrap_or("list").trim().to_ascii_lowercase();
    match action.as_str() {
        "list" => list_snapshot(),
        "apply" => apply_plan(&params),
        "" => Err("action is required: 'list' to see chats and folders, or 'apply' to sort them.".into()),
        other => Err(format!("Unknown action \"{other}\". Use \"list\" first, then \"apply\".")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Restore(Option<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            match self.0.take() {
                Some(v) => std::env::set_var("ZWORK_HOME", v),
                None => std::env::remove_var("ZWORK_HOME"),
            }
        }
    }

    fn with_temp_home<T>(f: impl FnOnce() -> T) -> T {
        let _guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let restore = Restore(std::env::var("ZWORK_HOME").ok());
        let home = std::env::temp_dir().join(format!("zwork-organizer-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&home).unwrap();
        std::env::set_var("ZWORK_HOME", &home);
        let out = f();
        drop(restore);
        let _ = std::fs::remove_dir_all(&home);
        out
    }

    #[test]
    fn list_and_apply_create_folders_and_move_chats() {
        with_temp_home(|| {
            let mut a = crate::chatstore::create("Quarterly taxes", "m", "");
            crate::chatstore::save(&a);
            let mut b = crate::chatstore::create("Invoice receipts", "m", "");
            crate::chatstore::save(&b);
            let mut c = crate::chatstore::create("Landing page copy", "m", "");
            crate::chatstore::save(&c);
            a = crate::chatstore::get(&a.id).unwrap();
            b = crate::chatstore::get(&b.id).unwrap();
            c = crate::chatstore::get(&c.id).unwrap();

            let listed: Value = serde_json::from_str(&execute(json!({ "action": "list" })).unwrap()).unwrap();
            assert_eq!(listed["chats"].as_array().unwrap().len(), 3);
            assert!(listed["folders"].as_array().unwrap().is_empty());

            // Bad plan: invented chat id is rejected before anything changes.
            let err = execute(json!({ "action": "apply", "folders": [{ "name": "Taxes", "chat_ids": ["nope"] }] })).unwrap_err();
            assert!(err.contains("not a chat id"));

            // Duplicate assignment is rejected.
            let err = execute(json!({ "action": "apply", "folders": [
                { "name": "Taxes", "chat_ids": [a.id] },
                { "name": "Admin", "chat_ids": [a.id] }
            ] })).unwrap_err();
            assert!(err.contains("assigned to both"));

            let summary = execute(json!({ "action": "apply", "folders": [
                { "name": "Taxes 2026", "description": "Returns and receipts", "chat_ids": [a.id, b.id] },
                { "name": "Website", "chat_ids": [c.id] }
            ] })).unwrap();
            assert!(summary.contains("Taxes 2026: 2 chats"), "{summary}");
            assert!(summary.contains("Website: 1 chat"), "{summary}");

            let projects = load_projects();
            assert_eq!(projects.len(), 2);
            let taxes = projects.iter().find(|p| p.name == "Taxes 2026").unwrap();
            let website = projects.iter().find(|p| p.name == "Website").unwrap();
            assert_eq!(crate::chatstore::get(&a.id).unwrap().project_id, taxes.id);
            assert_eq!(crate::chatstore::get(&b.id).unwrap().project_id, taxes.id);
            assert_eq!(crate::chatstore::get(&c.id).unwrap().project_id, website.id);
            assert_eq!(taxes.meta["chat_ids"].as_array().unwrap().len(), 2);

            // Reuse existing folder by name, move one chat out, clear a chat.
            let summary = execute(json!({ "action": "apply", "folders": [
                { "name": "taxes 2026", "chat_ids": [b.id] }
            ], "unfiled_chat_ids": [c.id] })).unwrap();
            assert!(summary.contains("Reused existing folders: Taxes 2026"), "{summary}");
            assert_eq!(crate::chatstore::get(&b.id).unwrap().project_id, taxes.id);
            assert_eq!(crate::chatstore::get(&a.id).unwrap().project_id, taxes.id);
            assert_eq!(crate::chatstore::get(&c.id).unwrap().project_id, "");
            let taxes = load_projects().into_iter().find(|p| p.name == "Taxes 2026").unwrap();
            assert_eq!(taxes.meta["chat_ids"].as_array().unwrap().len(), 2);
            assert_eq!(taxes.meta["description"].as_str(), Some("Returns and receipts"));
            // Clean up the empty folders this test created in Documents/zWork.
            for p in load_projects() {
                if let Some(folder) = p.meta.get("folder").and_then(Value::as_str) {
                    let path = std::path::Path::new(folder);
                    let _ = std::fs::remove_dir(path);
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::remove_dir(parent);
                    }
                }
            }
        });
    }

    #[test]
    fn apply_requires_valid_shape() {
        with_temp_home(|| {
            assert!(execute(json!({ "action": "sort" })).unwrap_err().contains("Unknown action"));
            assert!(execute(json!({ "action": "apply" })).unwrap_err().contains("folders is required"));
            let _ = crate::chatstore::create("One chat", "m", "");
            let err = execute(json!({ "action": "apply", "folders": [{ "name": "X", "chat_ids": [] }], "unfiled_chat_ids": [] }));
            // Empty folder list with all chats empty is structurally allowed; a blank name is not.
            assert!(err.is_ok(), "{err:?}");
            assert!(execute(json!({ "action": "apply", "folders": [{ "name": "   ", "chat_ids": [] }] })).unwrap_err().contains("name is required"));
        });
    }
}
