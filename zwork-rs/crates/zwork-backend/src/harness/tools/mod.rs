//! Port of pi's core coding tools (`core/tools/*`): read, write, edit,
//! bash, grep, find, ls — and web_fetch (opencode's webfetch) — plus the shared truncation / path / walking
//! infrastructure they build on. grep and find use a native walker
//! instead of shelling out to rg/fd so zWork ships no extra binaries.
//!
//! The extended dev toolset (`apply_patch`, `symbols`, `git`, background
//! `bash` + `bash_output` + `kill_shell`) is added for models the user
//! added themselves (non-zWork providers such as opencode or custom
//! endpoints) through [`CodingExtras`].

pub mod apply_patch;
pub mod background;
pub mod bash;
pub mod edit;
pub mod edit_diff;
pub mod file_mutation_queue;
pub mod find;
pub mod git;
pub mod grep;
pub mod image;
pub mod ls;
pub mod output_accumulator;
pub mod path_utils;
pub mod persistent;
pub mod read;
pub mod symbols;
pub mod truncate;
pub mod walk;
pub mod web_fetch;
pub mod write;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use crate::harness::agent_types::DynTool;

pub use apply_patch::ApplyPatchTool;
pub use background::{BashOutputTool, KillShellTool};
pub use bash::BashTool;
pub use edit::EditTool;
pub use find::FindTool;
pub use git::GitTool;
pub use grep::GrepTool;
pub use ls::LsTool;
pub use read::{ReadTool, SupportsImagesFn};
pub use symbols::SymbolsTool;
pub use web_fetch::WebFetchTool;
pub use write::WriteTool;

/// Default timeout for foreground commands on the own-model dev toolset
/// (three minutes). `bash` keeps no default timeout for zWork-hosted models.
pub const OWN_MODEL_BASH_TIMEOUT_SECS: u64 = 180;

/// Extra capabilities added on top of the base coding tools.
#[derive(Clone, Default)]
pub struct CodingExtras {
    /// `apply_patch`, `symbols`, `git` (and restricted git actions in plan mode).
    pub dev_tools: bool,
    /// `bash(run_in_background)` plus `bash_output` and `kill_shell`.
    pub background_bash: bool,
    /// Default timeout for foreground `bash` calls (None keeps no default).
    pub bash_default_timeout_secs: Option<u64>,
    /// Plan mode: git is restricted to read-only actions; mutating extras are
    /// left out by the caller (or here for apply_patch / kill_shell).
    pub plan_mode: bool,
    /// Run foreground `bash` commands in a persistent shell session keyed by
    /// this value (the chat id). Background commands always start fresh.
    pub persistent_shell_key: Option<String>,
}

impl CodingExtras {
    /// The own-model dev toolset: everything above, with a default command timeout.
    pub fn own_model(plan_mode: bool) -> Self {
        Self {
            dev_tools: true,
            background_bash: true,
            bash_default_timeout_secs: Some(OWN_MODEL_BASH_TIMEOUT_SECS),
            plan_mode,
            persistent_shell_key: None,
        }
    }
}

/// Build the default coding tool set for `cwd` in pi's canonical order.
pub fn create_coding_tools(cwd: &Path, supports_images: Option<SupportsImagesFn>) -> Vec<DynTool> {
    create_coding_tools_with(cwd, supports_images, CodingExtras::default())
}

/// Build the coding tool set, optionally extended with the own-model dev
/// tools. In plan mode only tools that don't change files or run commands
/// are included (read, grep, find, ls, web_fetch, symbols, and git listing).
pub fn create_coding_tools_with(cwd: &Path, supports_images: Option<SupportsImagesFn>, extras: CodingExtras) -> Vec<DynTool> {
    let mut tools: Vec<DynTool> = vec![
        Arc::new(ReadTool::new(cwd, supports_images)),
        Arc::new(BashTool::new(cwd)),
        Arc::new(EditTool::new(cwd)),
        Arc::new(WriteTool::new(cwd)),
        Arc::new(GrepTool::new(cwd)),
        Arc::new(FindTool::new(cwd)),
        Arc::new(LsTool::new(cwd)),
        Arc::new(WebFetchTool),
    ];

    if extras.dev_tools || extras.background_bash || extras.bash_default_timeout_secs.is_some() || extras.persistent_shell_key.is_some() {
        let mut bash = BashTool::new(cwd);
        if let Some(secs) = extras.bash_default_timeout_secs {
            bash = bash.with_default_timeout(secs);
        }
        if extras.background_bash {
            bash = bash.with_background(true);
        }
        if let Some(key) = &extras.persistent_shell_key {
            bash = bash.with_persistent_shell(key.clone());
        }
        tools[1] = Arc::new(bash);
    }

    if extras.dev_tools {
        tools.push(Arc::new(SymbolsTool::new(cwd)));
        tools.push(Arc::new(GitTool::new(cwd).read_only_only(extras.plan_mode)));
        if !extras.plan_mode {
            tools.push(Arc::new(ApplyPatchTool::new(cwd)));
        }
    }
    if extras.background_bash {
        tools.push(Arc::new(BashOutputTool));
        if !extras.plan_mode {
            tools.push(Arc::new(KillShellTool));
        }
    }

    if extras.plan_mode {
        // pi's plan-mode cut for the base tools: only read-only tools remain
        // (the harness drops the write/mutating tools by name too; doing it
        // here keeps standalone callers honest).
        tools.retain(|t| !matches!(t.name(), "bash" | "write" | "edit" | "apply_patch" | "kill_shell"));
    }

    tools
}

/// Stop background shells and persistent shell sessions (backend shutdown).
pub fn kill_all_shells() {
    background::kill_all();
    persistent::kill_all();
}

/// Collect `prompt_snippet` / `prompt_guidelines` from tools for
/// the system prompt.
pub fn collect_prompt_contributions(tools: &[DynTool]) -> (HashMap<String, String>, HashMap<String, Vec<String>>) {
    let mut snippets = HashMap::new();
    let mut guidelines = HashMap::new();
    for t in tools {
        if let Some(s) = t.prompt_snippet() {
            snippets.insert(t.name().to_string(), s.to_string());
        }
        let g = t.prompt_guidelines();
        if !g.is_empty() {
            guidelines.insert(t.name().to_string(), g);
        }
    }
    (snippets, guidelines)
}
