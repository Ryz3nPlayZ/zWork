//! The one way zWork writes a time of day.

use chrono::NaiveTime;

/// "2:10 PM", as in chat. ponytail: always 12-hour; reading the computer's own 12/24-hour setting goes here.
pub fn clock(at: NaiveTime) -> String {
    at.format("%-I:%M %p").to_string()
}

/// The same for a stored time such as "09:00"; anything else is shown as it is.
pub fn clock_text(stored: &str) -> String {
    NaiveTime::parse_from_str(stored, "%H:%M").map_or_else(|_| stored.to_string(), clock)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_time_of_day() {
        assert_eq!(clock_text("09:00"), "9:00 AM");
        assert_eq!(clock_text("14:10"), "2:10 PM");
        assert_eq!(clock_text("soon"), "soon");
    }
}
