//! Settings → Usage: what this month cost, and the monthly spending limit
//! (THE-122). Everything comes from what chats already record per reply, so
//! deleted chats drop out of the totals.

use crate::chatstore::{Chat, ChatMessage};
use chrono::{DateTime, Datelike, Local, TimeZone};
use serde::Serialize;

/// Calls a plan pays for (zWork's own, the user's ChatGPT plan, or
/// another app's own account), not a key
/// the user is billed for.
fn plan_pays(provider: &str) -> bool {
    provider == "zwork_router" || provider == crate::chatgpt::PROVIDER || provider == crate::acp::PROVIDER
}

/// Whether replies from this model are billed to the user's own account: a
/// model added with their key in Settings → Models, or Claude Code's sign-in.
/// Everything else runs on the zWork plan or the ChatGPT plan.
pub fn billed_to_you(model_id: &str, custom_ids: &[String]) -> bool {
    model_id == "__claude_code__" || custom_ids.iter().any(|id| id == model_id)
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Day {
    /// `YYYY-MM-DD`, local time.
    pub day: String,
    pub spent: f64,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct TopChat {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub spent: f64,
    /// Replies this month, whoever paid for them.
    pub replies: u32,
}

/// This month's replies from one model, whoever paid for them.
#[derive(Serialize, Debug, PartialEq)]
pub struct ModelUse {
    /// As the provider names it (`claude-sonnet-4-5`, `deepseek-v4-flash`…).
    pub model: String,
    pub replies: u32,
    /// List-price value of those replies, billed or not.
    pub cost: f64,
    /// The part of `cost` billed to the user's own keys.
    pub spent: f64,
}

#[derive(Serialize, Debug, Default)]
pub struct Month {
    /// `YYYY-MM`, local time.
    pub month: String,
    /// Billed to the user's own keys this month, US dollars at list price.
    pub spent: f64,
    /// List-price value of replies a plan paid for.
    pub plan_covered: f64,
    /// Replies that used a model with no known price (not in either total).
    pub unpriced: u32,
    /// Day 1 to today.
    pub days: Vec<Day>,
    /// Up to five chats that cost the most this month (then the busiest), most first.
    pub top_chats: Vec<TopChat>,
    /// Every model that replied this month, most replies first.
    pub by_model: Vec<ModelUse>,
}

/// One reply's cost, whether it's billed to you, whether its price is known, and its model if recorded.
fn reply_cost(m: &ChatMessage, chat_billed: bool) -> Option<(f64, bool, bool, &str)> {
    if let Some(s) = &m.spend {
        let billed = if s.provider.is_empty() { chat_billed } else { !plan_pays(&s.provider) };
        return Some((s.cost, billed, s.unpriced, &s.model));
    }
    // Replies saved before `spend` existed: the row holds the run total.
    // shortcut: a run split over several rows counts twice here; only older chats have these.
    let u = m.usage.as_ref()?;
    let cost = u.pointer("/cost/total").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let tokens = u.get("totalTokens").and_then(|v| v.as_u64()).unwrap_or(0);
    Some((cost, chat_billed, tokens > 0 && cost == 0.0, ""))
}

/// Add up this month (in `now`'s time zone) across `chats`.
pub fn summarize<Tz: TimeZone>(chats: &[Chat], now: &DateTime<Tz>, custom_ids: &[String]) -> Month {
    let tz = now.timezone();
    let mut month = Month {
        month: format!("{:04}-{:02}", now.year(), now.month()),
        days: (1..=now.day())
            .map(|d| Day { day: format!("{:04}-{:02}-{:02}", now.year(), now.month(), d), spent: 0.0 })
            .collect(),
        ..Default::default()
    };
    let mut top = Vec::new();
    let mut models: Vec<ModelUse> = Vec::new();
    for chat in chats {
        let chat_billed = billed_to_you(&chat.model, custom_ids);
        let mut chat_spent = 0.0;
        let mut chat_replies = 0;
        // Rewound replies were still paid for.
        let rows = chat.messages.iter().chain(chat.branches.iter().flat_map(|b| b.messages.iter()));
        for m in rows.filter(|m| m.role == "assistant") {
            let Some((cost, billed, unpriced, model)) = reply_cost(m, chat_billed) else { continue };
            let Some(at) = tz.timestamp_millis_opt(m.created_at as i64).single() else { continue };
            if at.year() != now.year() || at.month() != now.month() || at.day() > now.day() {
                continue;
            }
            if unpriced {
                month.unpriced += 1;
            }
            chat_replies += 1;
            // Rows saved before the model was recorded count under the chat's model.
            let model = if model.is_empty() { chat.model.as_str() } else { model };
            let i = match models.iter().position(|u| u.model == model) {
                Some(i) => i,
                None => {
                    models.push(ModelUse { model: model.to_string(), replies: 0, cost: 0.0, spent: 0.0 });
                    models.len() - 1
                }
            };
            models[i].replies += 1;
            models[i].cost += cost;
            if billed {
                models[i].spent += cost;
            }
            if !billed {
                month.plan_covered += cost;
                continue;
            }
            month.spent += cost;
            month.days[at.day() as usize - 1].spent += cost;
            chat_spent += cost;
        }
        if chat_replies > 0 {
            top.push(TopChat { id: chat.id.clone(), title: chat.title.clone(), kind: chat.kind.clone(), spent: chat_spent, replies: chat_replies });
        }
    }
    top.sort_by(|a, b| b.spent.total_cmp(&a.spent).then(b.replies.cmp(&a.replies)));
    top.truncate(5);
    month.top_chats = top;
    models.sort_by(|a, b| b.replies.cmp(&a.replies).then(b.cost.total_cmp(&a.cost)));
    month.by_model = models;
    month
}

/// Every saved chat. Unreadable files are skipped.
fn all_chats() -> Vec<Chat> {
    let Ok(entries) = std::fs::read_dir(crate::paths::chats_dir()) else { return Vec::new() };
    entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_str(&std::fs::read_to_string(e.path()).ok()?).ok())
        .collect()
}

/// Ids of the models in Settings → Models that run on the user's own key. The
/// zWork plan's models are listed there too, under the `zwork_router` credential.
fn own_key_ids(s: &crate::settings::Settings) -> Vec<String> {
    s.custom_models.iter().filter(|m| !plan_pays(&m.credential)).map(|m| m.id.clone()).collect()
}

pub fn this_month(s: &crate::settings::Settings) -> Month {
    // shortcut: reads every chat file on each call; keep a running monthly total if that gets slow.
    summarize(&all_chats(), &Local::now(), &own_key_ids(s))
}

#[derive(Debug, PartialEq)]
pub enum Gate {
    Go,
    /// At 80% or more: the run goes ahead with this note.
    Warn(String),
    /// At or over the limit: the run doesn't start.
    Stop(String),
}

/// `$20` or `$12.50`.
pub fn money(usd: f64) -> String {
    if (usd - usd.round()).abs() < 0.005 { format!("${:.0}", usd.round()) } else { format!("${usd:.2}") }
}

/// Compare this month's spend with the limit (0 = no limit).
pub fn gate(spent: f64, limit: f64) -> Gate {
    if limit <= 0.0 {
        Gate::Go
    } else if spent >= limit {
        Gate::Stop(format!(
            "You've reached your monthly limit of {}. Raise it in Settings → Usage.",
            money(limit)
        ))
    } else if spent >= limit * 0.8 {
        Gate::Warn(format!(
            "You've spent {} of your {} monthly limit.",
            money(spent),
            money(limit)
        ))
    } else {
        Gate::Go
    }
}

/// Whether a run on `model_id` may start. Only runs billed to the user's own
/// keys count against the limit, so plan models always go ahead.
pub fn check(model_id: &str) -> Gate {
    let s = crate::settings::load();
    if s.monthly_limit_usd <= 0.0 || !billed_to_you(model_id, &own_key_ids(&s)) {
        return Gate::Go;
    }
    gate(this_month(&s).spent, s.monthly_limit_usd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chatstore::RowSpend;
    use chrono::FixedOffset;

    fn reply(at: DateTime<FixedOffset>, cost: f64, provider: &str) -> ChatMessage {
        serde_json::from_value(serde_json::json!({
            "id": "m", "role": "assistant", "content": "", "created_at": at.timestamp_millis(),
        }))
        .map(|mut m: ChatMessage| {
            m.spend = Some(RowSpend { cost, tokens: 100, provider: provider.into(), unpriced: cost == 0.0, model: format!("{provider}-model") });
            m
        })
        .unwrap()
    }

    fn chat(id: &str, model: &str, messages: Vec<ChatMessage>) -> Chat {
        let mut c: Chat = serde_json::from_value(serde_json::json!({
            "id": id, "title": format!("Chat {id}"), "created_at": 0, "updated_at": 0, "model": model,
        }))
        .unwrap();
        c.messages = messages;
        c
    }

    #[test]
    fn totals_this_month_by_day_and_payer() {
        let tz = FixedOffset::east_opt(-5 * 3600).unwrap();
        let now = tz.with_ymd_and_hms(2026, 12, 14, 12, 0, 0).unwrap();
        let day = |d: u32, h: u32| tz.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap();
        let chats = vec![
            chat("a", "my-claude", vec![reply(day(1, 9), 1.25, "anthropic"), reply(day(14, 8), 0.5, "anthropic")]),
            // Last month and a plan reply: neither counts as spent.
            chat("b", "deepseek-flash", vec![
                reply(tz.with_ymd_and_hms(2026, 11, 30, 23, 0, 0).unwrap(), 9.0, "anthropic"),
                reply(day(3, 10), 2.0, "zwork_router"),
            ]),
            // No known price.
            chat("c", "my-local", vec![reply(day(2, 10), 0.0, "ollama")]),
            chat("d", "my-claude", vec![reply(day(14, 9), 3.0, "anthropic")]),
        ];
        let m = summarize(&chats, &now, &["my-claude".into()]);
        assert_eq!(m.month, "2026-12");
        assert_eq!(m.spent, 4.75);
        assert_eq!(m.plan_covered, 2.0);
        assert_eq!(m.unpriced, 1);
        assert_eq!(m.days.len(), 14);
        assert_eq!(m.days[0].spent, 1.25);
        assert_eq!(m.days[13], Day { day: "2026-12-14".into(), spent: 3.5 });
        // Chats that cost you money first, then the busiest; last month's reply doesn't count.
        assert_eq!(m.top_chats.iter().map(|c| (c.id.as_str(), c.replies)).collect::<Vec<_>>(), [("d", 1), ("a", 2), ("b", 1), ("c", 1)]);
        let by_model: Vec<_> = m.by_model.iter().map(|u| (u.model.as_str(), u.replies, u.cost, u.spent)).collect();
        assert_eq!(by_model, [("anthropic-model", 3, 4.75, 4.75), ("zwork_router-model", 1, 2.0, 0.0), ("ollama-model", 1, 0.0, 0.0)]);
    }

    #[test]
    fn older_rows_fall_back_to_the_chat_model() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let now = tz.with_ymd_and_hms(2026, 12, 14, 12, 0, 0).unwrap();
        let mut old = reply(tz.with_ymd_and_hms(2026, 12, 5, 0, 0, 0).unwrap(), 0.0, "");
        old.spend = None;
        old.usage = Some(serde_json::json!({ "totalTokens": 10, "cost": { "total": 0.4 } }));
        let m = summarize(&[chat("a", "__claude_code__", vec![old.clone()])], &now, &[]);
        assert_eq!(m.spent, 0.4);
        assert_eq!(m.by_model[0].model, "__claude_code__");
        let m = summarize(&[chat("a", "deepseek-flash", vec![old])], &now, &[]);
        assert_eq!((m.spent, m.plan_covered), (0.0, 0.4));
    }

    #[test]
    fn limit_gate() {
        assert_eq!(gate(100.0, 0.0), Gate::Go);
        assert_eq!(gate(7.99, 10.0), Gate::Go);
        assert_eq!(gate(8.0, 10.0), Gate::Warn("You've spent $8 of your $10 monthly limit.".into()));
        assert_eq!(
            gate(10.0, 10.0),
            Gate::Stop("You've reached your monthly limit of $10. Raise it in Settings → Usage.".into())
        );
        assert_eq!(money(12.5), "$12.50");
        assert!(billed_to_you("__claude_code__", &[]));
        assert!(!billed_to_you("deepseek-flash", &["x".into()]));
    }

    #[test]
    fn plan_models_in_settings_are_not_own_keys() {
        let mut s: crate::settings::Settings = serde_json::from_value(serde_json::json!({})).unwrap();
        let model = |id: &str, credential: &str| crate::settings::CustomModel {
            id: id.into(),
            name: id.into(),
            shape: "openai".into(),
            credential: credential.into(),
            model_id: id.into(),
            base_url_override: String::new(),
        };
        s.custom_models = vec![model("zwork-auto", "zwork_router"), model("mine", "openai")];
        assert_eq!(own_key_ids(&s), vec!["mine".to_string()]);
    }
}
