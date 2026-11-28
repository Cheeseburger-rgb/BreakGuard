use chrono::Local;
use std::{fs, path::PathBuf};

#[derive(Clone, Debug)]
pub struct DailyStats {
    pub date: String,
    pub focus_seconds: u64,
    pub breaks_completed: u32,
}

impl Default for DailyStats {
    fn default() -> Self {
        Self { date: today(), focus_seconds: 0, breaks_completed: 0 }
    }
}

fn today() -> String { Local::now().format("%Y-%m-%d").to_string() }
fn path() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.join("breakguard.stats")))
        .unwrap_or_else(|| PathBuf::from("breakguard.stats"))
}

fn parse_for_date(text: &str, expected_date: &str) -> DailyStats {
    let mut stats = DailyStats {
        date: String::new(),
        focus_seconds: 0,
        breaks_completed: 0,
    };
    let mut found_date = false;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue; };
        match key.trim() {
            "date" => {
                stats.date = value.trim().to_string();
                found_date = true;
            }
            "focus_seconds" => stats.focus_seconds = value.trim().parse().unwrap_or(0),
            "breaks_completed" => stats.breaks_completed = value.trim().parse().unwrap_or(0),
            _ => {}
        }
    }
    if !found_date || stats.date != expected_date {
        DailyStats { date: expected_date.to_string(), focus_seconds: 0, breaks_completed: 0 }
    } else {
        stats
    }
}

impl DailyStats {
    pub fn load() -> Self {
        let expected_date = today();
        let Ok(text) = fs::read_to_string(path()) else {
            return DailyStats { date: expected_date, focus_seconds: 0, breaks_completed: 0 };
        };
        parse_for_date(&text, &expected_date)
    }

    pub fn save(&self) -> Result<(), String> {
        let text = format!("date={}\nfocus_seconds={}\nbreaks_completed={}\n", self.date, self.focus_seconds, self.breaks_completed);
        fs::write(path(), text).map_err(|e| format!("Could not save daily statistics: {e}"))
    }

    pub fn roll_day_if_needed(&mut self) {
        self.roll_day_to(&today());
    }

    fn roll_day_to(&mut self, expected_date: &str) {
        if self.date != expected_date {
            self.date = expected_date.to_string();
            self.focus_seconds = 0;
            self.breaks_completed = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_saved_daily_statistics() {
        let stats = parse_for_date(
            "date=2026-11-25\nfocus_seconds=3725\nbreaks_completed=4\n",
            "2026-11-25",
        );
        assert_eq!(stats.date, "2026-11-25");
        assert_eq!(stats.focus_seconds, 3725);
        assert_eq!(stats.breaks_completed, 4);
    }

    #[test]
    fn stale_statistics_are_reset_for_the_new_day() {
        let stats = parse_for_date(
            "date=2026-11-24\nfocus_seconds=9000\nbreaks_completed=8\n",
            "2026-11-25",
        );
        assert_eq!(stats.date, "2026-11-25");
        assert_eq!(stats.focus_seconds, 0);
        assert_eq!(stats.breaks_completed, 0);
    }

    #[test]
    fn malformed_statistics_values_default_to_zero() {
        let stats = parse_for_date(
            "date=2026-11-25\nfocus_seconds=bad\nbreaks_completed=oops\nunknown=10\n",
            "2026-11-25",
        );
        assert_eq!(stats.focus_seconds, 0);
        assert_eq!(stats.breaks_completed, 0);
    }

    #[test]
    fn missing_date_or_empty_file_produces_zeroed_current_day_stats() {
        let stats = parse_for_date("focus_seconds=42\n", "2026-11-25");
        assert_eq!(stats.date, "2026-11-25");
        assert_eq!(stats.focus_seconds, 0, "a file without a date must not be trusted");
        assert_eq!(stats.breaks_completed, 0);

        let empty = parse_for_date("", "2026-11-25");
        assert_eq!(empty.focus_seconds, 0);
        assert_eq!(empty.breaks_completed, 0);
    }

    #[test]
    fn rolling_to_a_new_day_clears_both_counters() {
        let mut stats = DailyStats {
            date: "2026-11-24".into(),
            focus_seconds: 7200,
            breaks_completed: 6,
        };
        stats.roll_day_to("2026-11-25");
        assert_eq!(stats.date, "2026-11-25");
        assert_eq!(stats.focus_seconds, 0);
        assert_eq!(stats.breaks_completed, 0);
    }

    #[test]
    fn rolling_twice_on_the_same_day_preserves_counters() {
        let mut stats = DailyStats {
            date: "2026-11-25".into(),
            focus_seconds: 1200,
            breaks_completed: 2,
        };
        stats.roll_day_to("2026-11-25");
        assert_eq!(stats.focus_seconds, 1200);
        assert_eq!(stats.breaks_completed, 2);
    }
}
