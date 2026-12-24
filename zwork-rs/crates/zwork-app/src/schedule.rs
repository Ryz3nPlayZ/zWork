//! Scheduled-task form logic: turns what the form shows into the request
//! body `/api/schedules` expects, and a saved task back into form values.
//! Same choices and rules as the React `ScheduleModal`.

use serde_json::{json, Value};

pub const MIN_INTERVAL_MINUTES: u32 = 15;
pub const DAY_NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const WEEKDAYS: [bool; 7] = [false, true, true, true, true, true, false];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Repeat {
    Daily,
    Weekdays,
    Days,
    Interval,
}

#[derive(Clone, Debug)]
pub struct Timing {
    pub repeat: Repeat,
    /// Sunday first, like the backend's weekday numbers.
    pub days: [bool; 7],
    pub time: String,
    pub amount: String,
    pub hours: bool,
}

impl Default for Timing {
    fn default() -> Self {
        Timing { repeat: Repeat::Daily, days: [false, true, false, false, false, false, false], time: "09:00".into(), amount: "60".into(), hours: false }
    }
}

/// The open New/Edit dialog. Text fields live in the app's inputs.
#[derive(Clone, Debug, Default)]
pub struct Form {
    /// Some = editing that task.
    pub edit_id: Option<String>,
    /// Mail-triggered tasks keep their trigger; only the text and switches change.
    pub email: bool,
    pub timing: Timing,
    pub only_changes: bool,
    pub enabled: bool,
    pub error: Option<String>,
    pub busy: bool,
}

/// Reads a saved task back into form values (React `initialRepeat`).
pub fn timing_from_task(t: &Value) -> Timing {
    let mut out = Timing::default();
    if let Some(m) = t.get("interval_minutes").and_then(Value::as_u64).filter(|m| *m > 0) {
        out.repeat = Repeat::Interval;
        out.hours = m >= 60 && m % 60 == 0;
        out.amount = if out.hours { m / 60 } else { m }.to_string();
        return out;
    }
    if let Some(time) = t.get("daily_time").and_then(Value::as_str) {
        out.time = time.to_string();
    }
    let mut days = [false; 7];
    if let Some(list) = t.get("daily_weekdays").and_then(Value::as_array) {
        for d in list.iter().filter_map(Value::as_u64) {
            days[(d % 7) as usize] = true;
        }
    }
    let n = days.iter().filter(|d| **d).count();
    out.repeat = if n == 0 || n == 7 {
        Repeat::Daily
    } else if days == WEEKDAYS {
        Repeat::Weekdays
    } else {
        out.days = days;
        Repeat::Days
    };
    out
}

/// "9:5" -> "09:05"; None when it isn't a real 24-hour time.
pub fn normalize_time(s: &str) -> Option<String> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60 && s.len() <= 5).then(|| format!("{h:02}:{m:02}"))
}

fn chosen_days(t: &Timing) -> Vec<u8> {
    let flags = match t.repeat {
        Repeat::Weekdays => WEEKDAYS,
        Repeat::Days => t.days,
        _ => [true; 7],
    };
    (0u8..7).filter(|i| flags[*i as usize]).collect()
}

fn interval_minutes(t: &Timing) -> Option<u32> {
    let n: f64 = t.amount.trim().parse().ok()?;
    let m = (n * if t.hours { 60.0 } else { 1.0 }).round();
    (m.is_finite() && m >= MIN_INTERVAL_MINUTES as f64 && m <= 525_600.0).then_some(m as u32)
}

/// The timing fields of the request. `clear_other` also sends nulls for the
/// unused kind (edit); create sends only the kind in use.
pub fn trigger_fields(t: &Timing, clear_other: bool) -> Result<Value, String> {
    if t.repeat == Repeat::Interval {
        let m = interval_minutes(t).ok_or("Pick 15 minutes or more.")?;
        return Ok(if clear_other {
            json!({ "interval_minutes": m, "daily_time": null, "daily_weekdays": null })
        } else {
            json!({ "interval_minutes": m })
        });
    }
    let time = normalize_time(&t.time).ok_or("Pick a time, like 09:00 or 14:30.")?;
    let days = chosen_days(t);
    if days.is_empty() {
        return Err("Pick at least one day.".into());
    }
    Ok(if clear_other {
        json!({ "interval_minutes": null, "daily_time": time, "daily_weekdays": days })
    } else {
        json!({ "daily_time": time, "daily_weekdays": days })
    })
}

/// Plain-language line under the form: "Weekdays at 9:00 AM".
pub fn describe(t: &Timing) -> String {
    if t.repeat == Repeat::Interval {
        return match interval_minutes(t) {
            Some(m) if m < 60 => format!("Every {m} minutes"),
            Some(m) if m == 60 => "Every hour".into(),
            Some(m) if m % 60 == 0 => format!("Every {} hours", m / 60),
            Some(m) => format!("Every {} h {} min", m / 60, m % 60),
            None => String::new(),
        };
    }
    let days = chosen_days(t);
    let when = match t.repeat {
        Repeat::Daily => "Every day".to_string(),
        Repeat::Weekdays => "Weekdays".to_string(),
        _ => days.iter().map(|d| DAY_NAMES[*d as usize]).collect::<Vec<_>>().join(", "),
    };
    format!("{when} at {}", crate::clock::clock_text(&normalize_time(&t.time).unwrap_or_else(|| t.time.clone())))
}

/// A name for a task nobody named: the first six words of the plan.
pub fn name_from(prompt: &str) -> String {
    let words: Vec<&str> = prompt.split_whitespace().take(6).collect();
    let s = words.join(" ");
    let s = s.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(repeat: Repeat) -> Timing {
        Timing { repeat, ..Timing::default() }
    }

    #[test]
    fn daily_sends_all_seven_days() {
        let v = trigger_fields(&t(Repeat::Daily), false).unwrap();
        assert_eq!(v, json!({ "daily_time": "09:00", "daily_weekdays": [0, 1, 2, 3, 4, 5, 6] }));
    }

    #[test]
    fn weekdays_and_some_days() {
        assert_eq!(trigger_fields(&t(Repeat::Weekdays), false).unwrap()["daily_weekdays"], json!([1, 2, 3, 4, 5]));
        let mut x = t(Repeat::Days);
        x.days = [true, false, false, false, false, false, true];
        assert_eq!(trigger_fields(&x, false).unwrap()["daily_weekdays"], json!([0, 6]));
        x.days = [false; 7];
        assert!(trigger_fields(&x, false).is_err());
    }

    #[test]
    fn interval_units_and_minimum() {
        let mut x = t(Repeat::Interval);
        x.amount = "2".into();
        x.hours = true;
        assert_eq!(trigger_fields(&x, false).unwrap(), json!({ "interval_minutes": 120 }));
        x.hours = false;
        x.amount = "10".into();
        assert!(trigger_fields(&x, false).is_err());
        x.amount = "abc".into();
        assert!(trigger_fields(&x, false).is_err());
        x.amount = "15".into();
        assert_eq!(trigger_fields(&x, true).unwrap()["daily_time"], Value::Null);
    }

    #[test]
    fn edit_clears_the_other_kind() {
        let v = trigger_fields(&t(Repeat::Daily), true).unwrap();
        assert_eq!(v["interval_minutes"], Value::Null);
    }

    #[test]
    fn times_are_checked() {
        assert_eq!(normalize_time("9:05").as_deref(), Some("09:05"));
        assert_eq!(normalize_time("23:59").as_deref(), Some("23:59"));
        assert!(normalize_time("24:00").is_none());
        assert!(normalize_time("noon").is_none());
        let mut x = t(Repeat::Daily);
        x.time = "7pm".into();
        assert!(trigger_fields(&x, false).is_err());
    }

    #[test]
    fn saved_tasks_read_back() {
        let a = timing_from_task(&json!({ "interval_minutes": 120 }));
        assert_eq!((a.repeat, a.hours, a.amount.as_str()), (Repeat::Interval, true, "2"));
        let b = timing_from_task(&json!({ "interval_minutes": 45 }));
        assert_eq!((b.hours, b.amount.as_str()), (false, "45"));
        let c = timing_from_task(&json!({ "daily_time": "08:30", "daily_weekdays": [1, 2, 3, 4, 5] }));
        assert_eq!((c.repeat, c.time.as_str()), (Repeat::Weekdays, "08:30"));
        let d = timing_from_task(&json!({ "daily_time": "08:30", "daily_weekdays": [0, 6] }));
        assert_eq!(d.repeat, Repeat::Days);
        assert!(d.days[0] && d.days[6] && !d.days[3]);
        let e = timing_from_task(&json!({ "daily_time": "08:30", "daily_weekdays": [0, 1, 2, 3, 4, 5, 6] }));
        assert_eq!(e.repeat, Repeat::Daily);
    }

    #[test]
    fn describes_and_names() {
        assert_eq!(describe(&t(Repeat::Weekdays)), "Weekdays at 9:00 AM");
        let mut x = t(Repeat::Interval);
        x.amount = "90".into();
        assert_eq!(describe(&x), "Every 1 h 30 min");
        assert_eq!(name_from("  look through the emails I got since yesterday. List them"), "Look through the emails I got");
        assert_eq!(name_from(""), "");
    }
}
