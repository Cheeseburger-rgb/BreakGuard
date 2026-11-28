//! One daily, user-scheduled break-free window.
//!
//! A booking may be rescheduled any number of times before its start. Once it
//! starts (or is missed), it is consumed until the next local calendar day.
//! The file is a small flat JSON object stored in the user's application-data
//! directory so project updates do not erase the daily allowance.

use chrono::{DateTime, Duration as ChronoDuration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike};
use std::{fs, path::PathBuf, time::Duration};

pub const ALLOWED_DURATIONS: [u32; 5] = [60, 75, 90, 105, 120];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreePeriodStatus {
    Available,
    Scheduled,
    Active,
    Used,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreePeriodEvent {
    None,
    Started,
    Ended,
    Missed,
    DayReset,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreePeriodRecord {
    pub date: String,
    pub start_minute: u32,
    pub duration_minutes: u32,
    pub status: FreePeriodStatus,
}

pub struct DailyFreePeriod {
    record: Option<FreePeriodRecord>,
    path: Option<PathBuf>,
}

impl DailyFreePeriod {
    pub fn load() -> Self {
        let path = data_path();
        let temporary = temp_path(&path);
        let main_record = fs::read_to_string(&path).ok().and_then(|s| parse_record(&s));
        let recovered_from_temp = main_record.is_none();
        let record = main_record.or_else(|| fs::read_to_string(&temporary).ok().and_then(|s| parse_record(&s)));
        let mut store = Self { record, path: Some(path) };
        // Recover a valid temporary file left by an interrupted atomic write.
        if recovered_from_temp && store.record.is_some() {
            if let Err(error) = store.persist() { eprintln!("BreakGuard daily free-period recovery: {error}"); }
        }
        let _ = fs::remove_file(temporary);
        if let Err(error) = store.refresh_at(Local::now()) {
            eprintln!("BreakGuard daily free-period load: {error}");
        }
        store
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self { record: None, path: None }
    }

    pub fn record(&self) -> Option<&FreePeriodRecord> {
        self.record.as_ref()
    }

    pub fn status(&self) -> FreePeriodStatus {
        self.record.as_ref().map(|r| r.status).unwrap_or(FreePeriodStatus::Available)
    }

    pub fn is_active(&self) -> bool { self.status() == FreePeriodStatus::Active }

    pub fn can_edit_at(&self, now: DateTime<Local>) -> bool {
        match self.record.as_ref() {
            None => Self::has_minimum_slot_today(now),
            Some(record) if record.date != date_key(now.date_naive()) => Self::has_minimum_slot_today(now),
            Some(record) if record.status == FreePeriodStatus::Scheduled => {
                datetime_for(record.date.as_str(), record.start_minute)
                    .is_some_and(|start| now < start)
            }
            Some(_) => false,
        }
    }

    pub fn can_edit(&self) -> bool { self.can_edit_at(Local::now()) }

    pub fn start_minute(&self) -> Option<u32> { self.record.as_ref().map(|r| r.start_minute) }

    pub fn duration_minutes(&self) -> Option<u32> { self.record.as_ref().map(|r| r.duration_minutes) }

    pub fn remaining_seconds_at(&self, now: DateTime<Local>) -> Option<u64> {
        let record = self.record.as_ref()?;
        if record.status != FreePeriodStatus::Active || record.date != date_key(now.date_naive()) {
            return None;
        }
        let end = end_datetime(record)?;
        let remaining = end.signed_duration_since(now).num_seconds();
        Some(remaining.max(0) as u64)
    }

    pub fn remaining_seconds(&self) -> Option<u64> { self.remaining_seconds_at(Local::now()) }

    /// True when a pending free period begins before the currently scheduled
    /// break would be due, so the save-work warning should wait until the
    /// countdown resumes after the free period.
    pub fn will_start_before_deadline(&self, now: DateTime<Local>, seconds_until_deadline: Duration) -> bool {
        let Some(record) = self.record.as_ref() else { return false; };
        if record.status != FreePeriodStatus::Scheduled || record.date != date_key(now.date_naive()) {
            return false;
        }
        let Some(start) = datetime_for(&record.date, record.start_minute) else { return false; };
        start <= now + ChronoDuration::seconds(seconds_until_deadline.as_secs().min(i64::MAX as u64) as i64)
    }

    pub fn end_time_label(&self) -> Option<String> {
        let record = self.record.as_ref()?;
        let end = end_datetime(record)?;
        if end.date_naive() != NaiveDate::parse_from_str(&record.date, "%Y-%m-%d").ok()? {
            Some(format!("00:00 (+1 day)"))
        } else {
            Some(end.format("%H:%M").to_string())
        }
    }

    /// Create today's booking or move its time/duration while it is still pending.
    /// Returns true when an existing pending booking was rescheduled.
    pub fn schedule_or_reschedule(
        &mut self,
        start_minute: u32,
        duration_minutes: u32,
        now: DateTime<Local>,
    ) -> Result<bool, String> {
        self.refresh_at(now.clone())?;
        if !ALLOWED_DURATIONS.contains(&duration_minutes) {
            return Err("Choose a free-period duration between 1 and 2 hours in 15-minute steps.".into());
        }
        if start_minute > 1439 {
            return Err("Choose a valid start time between 00:00 and 23:59.".into());
        }

        let today_key = date_key(now.date_naive());
        let rescheduling = match self.record.as_ref() {
            None => false,
            Some(record) if record.date != today_key => false,
            Some(record) if record.status == FreePeriodStatus::Scheduled => true,
            Some(record) if record.status == FreePeriodStatus::Active => {
                return Err("Your daily free period has already started and can no longer be changed.".into());
            }
            Some(_) => {
                return Err("You've already used today's free-period booking. A new one is available after midnight.".into());
            }
        };

        let start = datetime_for(&today_key, start_minute)
            .ok_or_else(|| "That local time does not exist because of a clock change. Choose another start time.".to_string())?;
        if start <= now {
            return Err("The free period must start later today. You can reschedule it before it begins.".into());
        }
        let end = start + ChronoDuration::minutes(duration_minutes as i64);
        let next_midnight = (now.date_naive().succ_opt().ok_or("Could not calculate the next day")?)
            .and_time(NaiveTime::MIN);
        if end.naive_local() > next_midnight {
            return Err("The free period must finish by midnight. Choose an earlier start time or a shorter duration.".into());
        }

        let previous = self.record.clone();
        self.record = Some(FreePeriodRecord {
            date: today_key,
            start_minute,
            duration_minutes,
            status: FreePeriodStatus::Scheduled,
        });
        if let Err(error) = self.persist() {
            self.record = previous;
            return Err(error);
        }
        Ok(rescheduling)
    }

    /// Advance the booking state using the current local wall clock.
    pub fn refresh_at(&mut self, now: DateTime<Local>) -> Result<FreePeriodEvent, String> {
        let today = date_key(now.date_naive());
        if let Some(record) = self.record.as_ref() {
            if record.date != today {
                let was_active = record.status == FreePeriodStatus::Active;
                self.record = None;
                self.remove_persisted()?;
                return Ok(if was_active { FreePeriodEvent::Ended } else { FreePeriodEvent::DayReset });
            }
        } else {
            return Ok(FreePeriodEvent::None);
        }

        let event = {
            let record = self.record.as_mut().expect("record was checked above");
            match datetime_for(&record.date, record.start_minute) {
                None => {
                    record.status = FreePeriodStatus::Used;
                    FreePeriodEvent::Missed
                }
                Some(start) => {
                    let end = start + ChronoDuration::minutes(record.duration_minutes as i64);
                    let now_reached_end = now >= end;
                    match record.status {
                        FreePeriodStatus::Scheduled if now_reached_end => {
                            record.status = FreePeriodStatus::Used;
                            FreePeriodEvent::Missed
                        }
                        FreePeriodStatus::Scheduled if now >= start => {
                            record.status = FreePeriodStatus::Active;
                            FreePeriodEvent::Started
                        }
                        FreePeriodStatus::Active if now_reached_end => {
                            record.status = FreePeriodStatus::Used;
                            FreePeriodEvent::Ended
                        }
                        _ => FreePeriodEvent::None,
                    }
                }
            }
        };
        if event != FreePeriodEvent::None { self.persist()?; }
        Ok(event)
    }

    pub fn refresh(&mut self) -> Result<FreePeriodEvent, String> { self.refresh_at(Local::now()) }

    pub fn suggested_start_minute(now: DateTime<Local>) -> Option<u32> {
        let target = now.clone() + ChronoDuration::minutes(30);
        let raw = target.hour() * 60 + target.minute();
        let rounded = ((raw + 14) / 15) * 15;
        if rounded <= 1439 && rounded + 60 <= 1440 {
            Some(rounded)
        } else {
            // If less than 30 minutes remain before the latest valid 1-hour
            // start, use 23:00 as the final same-day option.
            let latest_start = 23 * 60;
            let latest = datetime_for(&date_key(now.date_naive()), latest_start)?;
            if now < latest { Some(latest_start) } else { None }
        }
    }

    fn has_minimum_slot_today(now: DateTime<Local>) -> bool {
        // Start times are minute-granular and must be strictly in the future.
        // The latest valid start for the minimum one-hour duration is 23:00.
        // Comparing against that local timestamp avoids enabling the form at
        // 23:00:xx when no future one-hour slot can finish by midnight.
        let Some(latest_start) = datetime_for(&date_key(now.date_naive()), 23 * 60) else {
            return false;
        };
        now < latest_start
    }

    fn persist(&self) -> Result<(), String> {
        let (Some(path), Some(record)) = (&self.path, &self.record) else { return Ok(()); };
        let date = record.date.replace('\\', "").replace('"', "");
        let status = match record.status {
            FreePeriodStatus::Scheduled => "scheduled",
            FreePeriodStatus::Active => "active",
            FreePeriodStatus::Used => "used",
            FreePeriodStatus::Available => "available",
        };
        let json = format!(
            "{{\n  \"version\": 1,\n  \"date\": \"{date}\",\n  \"start_minute\": {},\n  \"duration_minutes\": {},\n  \"status\": \"{status}\"\n}}\n",
            record.start_minute, record.duration_minutes
        );
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Could not create BreakGuard data folder: {e}"))?;
        }
        let temporary = temp_path(path);
        fs::write(&temporary, json).map_err(|e| format!("Could not write daily free-period data: {e}"))?;
        if path.exists() {
            fs::remove_file(path).map_err(|e| format!("Could not replace daily free-period data: {e}"))?;
        }
        fs::rename(&temporary, path).map_err(|e| format!("Could not finalize daily free-period data: {e}"))?;
        Ok(())
    }

    fn remove_persisted(&self) -> Result<(), String> {
        if let Some(path) = &self.path {
            if path.exists() { fs::remove_file(path).map_err(|e| format!("Could not reset daily free-period data: {e}"))?; }
            let temporary = temp_path(path);
            if temporary.exists() { let _ = fs::remove_file(temporary); }
        }
        Ok(())
    }
}

fn data_path() -> PathBuf {
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("APPDATA") {
        return PathBuf::from(root).join("BreakGuard").join("daily_free_period.json");
    }
    #[cfg(not(windows))]
    if let Some(root) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(root).join("breakguard").join("daily_free_period.json");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config").join("breakguard").join("daily_free_period.json");
    }
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("daily_free_period.json")))
        .unwrap_or_else(|| PathBuf::from("daily_free_period.json"))
}

fn temp_path(path: &std::path::Path) -> PathBuf { path.with_extension("json.tmp") }

fn date_key(date: NaiveDate) -> String { date.format("%Y-%m-%d").to_string() }

fn datetime_for(date: &str, start_minute: u32) -> Option<DateTime<Local>> {
    if start_minute > 1439 { return None; }
    let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    let time = NaiveTime::from_hms_opt(start_minute / 60, start_minute % 60, 0)?;
    let naive = NaiveDateTime::new(date, time);
    Local.from_local_datetime(&naive).single().or_else(|| Local.from_local_datetime(&naive).earliest())
}

fn end_datetime(record: &FreePeriodRecord) -> Option<DateTime<Local>> {
    let start = datetime_for(&record.date, record.start_minute)?;
    Some(start + ChronoDuration::minutes(record.duration_minutes as i64))
}

fn next_midnight_local(date: NaiveDate) -> DateTime<Local> {
    let next = date.succ_opt().unwrap_or(date).and_time(NaiveTime::MIN);
    Local.from_local_datetime(&next).single()
        .or_else(|| Local.from_local_datetime(&next).earliest())
        .unwrap_or_else(Local::now)
}

fn parse_record(text: &str) -> Option<FreePeriodRecord> {
    let mut date = None;
    let mut start_minute = None;
    let mut duration_minutes = None;
    let mut status = None;
    for line in text.lines() {
        let line = line.trim().trim_matches(|c| c == '{' || c == '}' || c == ',');
        let Some((key, value)) = line.split_once(':') else { continue; };
        let key = key.trim().trim_matches('"');
        let value = value.trim().trim_matches(',').trim();
        let string_value = value.trim_matches('"');
        match key {
            "date" => date = Some(string_value.to_string()),
            "start_minute" => start_minute = value.parse::<u32>().ok(),
            "duration_minutes" => duration_minutes = value.parse::<u32>().ok(),
            "status" => status = Some(match string_value {
                "scheduled" => FreePeriodStatus::Scheduled,
                "active" => FreePeriodStatus::Active,
                "used" => FreePeriodStatus::Used,
                _ => return None,
            }),
            _ => {}
        }
    }
    let date = date?;
    NaiveDate::parse_from_str(&date, "%Y-%m-%d").ok()?;
    let start_minute = start_minute?;
    let duration_minutes = duration_minutes?;
    if start_minute > 1439 || !ALLOWED_DURATIONS.contains(&duration_minutes) { return None; }
    Some(FreePeriodRecord { date, start_minute, duration_minutes, status: status? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn local(date: &str, hour: u32, minute: u32) -> DateTime<Local> {
        let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap();
        let naive = date.and_hms_opt(hour, minute, 0).unwrap();
        Local.from_local_datetime(&naive).single().or_else(|| Local.from_local_datetime(&naive).earliest()).unwrap()
    }

    #[test]
    fn allows_one_daily_booking_and_rescheduling_before_start() {
        let mut free = DailyFreePeriod::in_memory();
        let now = local("2026-11-27", 15, 0);
        assert!(!free.schedule_or_reschedule(18 * 60, 90, now).unwrap());
        assert_eq!(free.status(), FreePeriodStatus::Scheduled);
        assert!(free.schedule_or_reschedule(19 * 60, 120, now).unwrap());
        assert_eq!(free.start_minute(), Some(19 * 60));
        assert_eq!(free.duration_minutes(), Some(120));
    }

    #[test]
    fn can_reschedule_repeatedly_before_start_and_only_one_record_exists() {
        let mut free = DailyFreePeriod::in_memory();
        let now = local("2026-11-27", 14, 0);
        assert!(!free.schedule_or_reschedule(17 * 60, 60, now).unwrap());
        assert!(free.schedule_or_reschedule(18 * 60, 75, now).unwrap());
        assert!(free.schedule_or_reschedule(19 * 60, 90, now).unwrap());
        assert!(free.schedule_or_reschedule(18 * 60 + 30, 120, now).unwrap());
        assert_eq!(free.status(), FreePeriodStatus::Scheduled);
        assert_eq!(free.start_minute(), Some(18 * 60 + 30));
        assert_eq!(free.duration_minutes(), Some(120));
    }

    #[test]
    fn cannot_change_or_extend_once_the_period_has_started() {
        let mut free = DailyFreePeriod::in_memory();
        let now = local("2026-11-27", 15, 0);
        free.schedule_or_reschedule(18 * 60, 60, now).unwrap();
        assert_eq!(free.refresh_at(local("2026-11-27", 18, 0)).unwrap(), FreePeriodEvent::Started);
        assert!(!free.can_edit_at(local("2026-11-27", 18, 5)));
        assert!(free.schedule_or_reschedule(19 * 60, 120, local("2026-11-27", 18, 5)).is_err());
    }

    #[test]
    fn period_ends_at_fixed_time_and_is_marked_used() {
        let mut free = DailyFreePeriod::in_memory();
        free.schedule_or_reschedule(18 * 60, 60, local("2026-11-27", 15, 0)).unwrap();
        free.refresh_at(local("2026-11-27", 18, 0)).unwrap();
        assert_eq!(free.remaining_seconds_at(local("2026-11-27", 18, 30)), Some(1800));
        assert_eq!(free.refresh_at(local("2026-11-27", 19, 0)).unwrap(), FreePeriodEvent::Ended);
        assert_eq!(free.status(), FreePeriodStatus::Used);
    }

    #[test]
    fn cannot_book_a_second_period_after_first_was_used() {
        let mut free = DailyFreePeriod::in_memory();
        free.schedule_or_reschedule(18 * 60, 60, local("2026-11-27", 15, 0)).unwrap();
        free.refresh_at(local("2026-11-27", 18, 0)).unwrap();
        free.refresh_at(local("2026-11-27", 19, 0)).unwrap();
        assert!(free.schedule_or_reschedule(20 * 60, 60, local("2026-11-27", 19, 5)).is_err());
    }

    #[test]
    fn allowance_resets_on_local_midnight() {
        let mut free = DailyFreePeriod::in_memory();
        free.schedule_or_reschedule(18 * 60, 60, local("2026-11-27", 15, 0)).unwrap();
        assert_eq!(free.refresh_at(local("2026-11-28", 0, 1)).unwrap(), FreePeriodEvent::DayReset);
        assert_eq!(free.status(), FreePeriodStatus::Available);
    }

    #[test]
    fn rejects_past_start_times_and_cross_midnight_periods() {
        let mut free = DailyFreePeriod::in_memory();
        let now = local("2026-11-27", 20, 0);
        assert!(free.schedule_or_reschedule(19 * 60, 60, now).is_err());
        assert!(free.schedule_or_reschedule(23 * 60, 120, now).is_err());
    }

    #[test]
    fn only_supported_one_to_two_hour_durations_are_accepted() {
        let mut free = DailyFreePeriod::in_memory();
        let now = local("2026-11-27", 15, 0);
        for allowed in ALLOWED_DURATIONS { assert!(free.schedule_or_reschedule(18 * 60, allowed, now).is_ok()); }
        for invalid in [0, 30, 59, 61, 119, 121, 180] { assert!(free.schedule_or_reschedule(18 * 60, invalid, now).is_err()); }
    }

    #[test]
    fn booking_missed_while_app_is_closed_is_consumed_for_the_day() {
        let mut free = DailyFreePeriod::in_memory();
        free.schedule_or_reschedule(18 * 60, 60, local("2026-11-27", 15, 0)).unwrap();
        assert_eq!(free.refresh_at(local("2026-11-27", 19, 30)).unwrap(), FreePeriodEvent::Missed);
        assert_eq!(free.status(), FreePeriodStatus::Used);
        assert!(!free.can_edit_at(local("2026-11-27", 19, 30)));
    }

    #[test]
    fn no_new_booking_is_available_at_or_after_latest_one_hour_start() {
        let mut free = DailyFreePeriod::in_memory();
        assert!(free.can_edit_at(local("2026-11-27", 22, 59)));
        assert!(!free.can_edit_at(local("2026-11-27", 23, 0)));
        assert!(!free.can_edit_at(local("2026-11-27", 23, 1)));
    }

    #[test]
    fn serializes_and_parses_a_flat_json_record() {
        let record = FreePeriodRecord { date: "2026-11-27".into(), start_minute: 1140, duration_minutes: 90, status: FreePeriodStatus::Scheduled };
        let status = "scheduled";
        let json = format!("{{\n  \"version\": 1,\n  \"date\": \"{}\",\n  \"start_minute\": {},\n  \"duration_minutes\": {},\n  \"status\": \"{}\"\n}}", record.date, record.start_minute, record.duration_minutes, status);
        assert_eq!(parse_record(&json), Some(record));
    }

    #[test]
    fn scheduling_persists_the_daily_booking_as_json() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("breakguard-free-period-{}-{unique}.json", std::process::id()));
        let mut free = DailyFreePeriod { record: None, path: Some(path.clone()) };
        free.schedule_or_reschedule(19 * 60, 90, local("2026-11-27", 15, 0)).unwrap();
        let contents = fs::read_to_string(&path).unwrap();
        let restored = parse_record(&contents).expect("persisted booking should parse");
        assert_eq!(restored.date, "2026-11-27");
        assert_eq!(restored.start_minute, 19 * 60);
        assert_eq!(restored.duration_minutes, 90);
        assert_eq!(restored.status, FreePeriodStatus::Scheduled);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn malformed_or_unsupported_json_does_not_create_a_booking() {
        assert!(parse_record("not json").is_none());
        assert!(parse_record("{\"date\":\"yesterday\"}").is_none());
    }
    #[test]
    fn pending_booking_can_be_moved_later_or_earlier_before_start() {
        let mut free = DailyFreePeriod::in_memory();
        let now = local("2026-11-27", 15, 0);
        free.schedule_or_reschedule(18 * 60, 60, now).unwrap();
        assert!(free.schedule_or_reschedule(17 * 60, 75, now).unwrap());
        assert_eq!(free.start_minute(), Some(17 * 60));
        assert_eq!(free.duration_minutes(), Some(75));
    }

    #[test]
    fn once_started_free_period_is_fixed_until_its_original_end() {
        let mut free = DailyFreePeriod::in_memory();
        free.schedule_or_reschedule(18 * 60, 90, local("2026-11-27", 15, 0)).unwrap();
        assert_eq!(free.refresh_at(local("2026-11-27", 18, 0)).unwrap(), FreePeriodEvent::Started);
        assert_eq!(free.remaining_seconds_at(local("2026-11-27", 18, 30)), Some(3600));
        assert!(free.schedule_or_reschedule(19 * 60, 120, local("2026-11-27", 18, 30)).is_err());
        assert_eq!(free.remaining_seconds_at(local("2026-11-27", 19, 29)), Some(60));
    }

    #[test]
    fn pending_free_period_suppresses_warning_for_a_break_due_during_it() {
        let mut free = DailyFreePeriod::in_memory();
        let now = local("2026-11-27", 17, 0);
        free.schedule_or_reschedule(18 * 60, 60, now).unwrap();
        assert!(free.will_start_before_deadline(now, Duration::from_secs(90 * 60)));
        assert!(!free.will_start_before_deadline(now, Duration::from_secs(30 * 60)));
    }

    #[test]
    fn a_period_can_end_exactly_at_midnight_but_not_after_it() {
        let mut free = DailyFreePeriod::in_memory();
        let now = local("2026-11-27", 20, 0);
        assert!(free.schedule_or_reschedule(22 * 60, 120, now).is_ok());
        let mut other = DailyFreePeriod::in_memory();
        assert!(other.schedule_or_reschedule(22 * 60 + 30, 120, now).is_err());
    }

}
