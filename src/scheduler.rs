use chrono::{Local, Timelike};
use std::time::{Duration, Instant};

use crate::{config::{AppConfig, EnforcementMode}, free_period::{DailyFreePeriod, FreePeriodEvent, FreePeriodStatus}, stats::DailyStats};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase { Countdown, Waiting, Break }

pub struct Scheduler {
    pub selected: AppConfig,
    active: AppConfig,
    pub phase: Phase,
    next_break_at: Option<Instant>,
    break_ends_at: Option<Instant>,
    held_remaining: Option<Duration>,
    pub manual_session_active: bool,
    pre_break_warning_pending: bool,
    pre_break_warning_sent: bool,
    pub stats: DailyStats,
    pub daily_free_period: DailyFreePeriod,
    free_period_started_pending: bool,
    pub test_mode: bool,
    pub should_quit: bool,
    last_stats_save: Instant,
}

impl Scheduler {
    pub fn new(config: AppConfig, test_mode: bool) -> Self {
        let now = Instant::now();
        #[cfg(test)]
        let daily_free_period = DailyFreePeriod::in_memory();
        #[cfg(not(test))]
        let daily_free_period = DailyFreePeriod::load();
        let mut this = Self {
            selected: config.clone(), active: config, phase: Phase::Waiting,
            next_break_at: None, break_ends_at: None,
            held_remaining: None, manual_session_active: false,
            pre_break_warning_pending: false, pre_break_warning_sent: false,
            stats: DailyStats::load(), daily_free_period, free_period_started_pending: false,
            test_mode, should_quit: false, last_stats_save: now,
        };
        if test_mode {
            this.next_break_at = Some(now + Duration::from_secs(10));
            this.phase = Phase::Countdown;
        } else {
            this.begin_cycle(now, None);
        }
        this
    }

    pub fn active_interval(&self) -> u32 { self.active.interval_minutes }
    pub fn active_break_length(&self) -> u32 { self.active.break_minutes }
    pub fn active_warning_minutes(&self) -> u32 { self.active.warning_minutes }
    pub fn active_config(&self) -> &AppConfig { &self.active }
    pub fn selected_config(&self) -> &AppConfig { &self.selected }
    pub fn is_break_active(&self) -> bool { self.phase == Phase::Break }
    pub fn config_is_pending(&self) -> bool { !same_schedule(&self.selected, &self.active) }
    pub fn free_period_status(&self) -> FreePeriodStatus { self.daily_free_period.status() }
    pub fn free_period_is_active(&self) -> bool { self.daily_free_period.is_active() }
    pub fn free_period_can_edit(&self) -> bool { self.daily_free_period.can_edit() }
    pub fn free_period_start_minute(&self) -> Option<u32> { self.daily_free_period.start_minute() }
    pub fn free_period_duration_minutes(&self) -> Option<u32> { self.daily_free_period.duration_minutes() }
    pub fn free_period_remaining_seconds(&self) -> Option<u64> { self.daily_free_period.remaining_seconds() }
    pub fn free_period_end_time_label(&self) -> Option<String> { self.daily_free_period.end_time_label() }

    pub fn schedule_or_reschedule_free_period(&mut self, start_minute: u32, duration_minutes: u32) -> Result<bool, String> {
        self.daily_free_period.schedule_or_reschedule(start_minute, duration_minutes, Local::now())
    }

    pub fn take_free_period_started(&mut self) -> bool {
        std::mem::take(&mut self.free_period_started_pending)
    }

    pub fn change_config(&mut self, mut cfg: AppConfig) -> Result<(), String> {
        cfg.sanitize();
        crate::config::save(&cfg)?;
        self.selected = cfg;
        // Visual preferences are immediate; scheduling preferences
        // remain snapshotted until the current break cycle has completed.
        self.active.accent = self.selected.accent.clone();
        self.active.quiet_mode = self.selected.quiet_mode;
        // With an active countdown/break, changes stay queued until that break
        // ends. A scheduled-hours window may temporarily hold a remaining
        // countdown, so preserve it. A stopped Manual Session is genuinely idle:
        // apply the new settings now and start a fresh interval when appropriate.
        let manual_idle = self.active.mode == EnforcementMode::Manual && !self.manual_session_active;
        let held_cycle = self.held_remaining.is_some() && !manual_idle;
        if !self.is_break_active() && self.next_break_at.is_none()
            && !held_cycle
        {
            self.active = self.selected.clone();
            if self.active.mode != EnforcementMode::Manual {
                self.manual_session_active = false;
            }
            let remaining = if manual_idle { None } else { self.held_remaining.take() };
            self.begin_cycle(Instant::now(), remaining);
        }
        Ok(())
    }

    pub fn start_manual_session(&mut self) {
        self.manual_session_active = true;
        if self.active.mode == EnforcementMode::Manual && self.next_break_at.is_none() && !self.is_break_active() {
            // Take the saved remainder before calling another &mut self method.
            // Keeping this as a local avoids overlapping mutable borrows.
            let remaining = self.held_remaining.take();
            self.begin_cycle(Instant::now(), remaining);
        }
    }

    pub fn stop_manual_session(&mut self) {
        self.manual_session_active = false;
        if self.active.mode == EnforcementMode::Manual && !self.is_break_active() {
            self.store_remaining_and_clear_deadline(Instant::now());
            self.phase = Phase::Waiting;
        }
    }

    pub fn start_break_now(&mut self) -> bool {
        if self.free_period_is_active() || self.is_break_active() { return false; }
        self.begin_break(Instant::now());
        true
    }

    /// Returns true exactly once when the configured advance warning threshold is reached.
    /// A value of zero disables normal warnings. Test mode keeps its five-second lead-in.
    pub fn take_pre_break_warning(&mut self) -> bool {
        std::mem::take(&mut self.pre_break_warning_pending)
    }

    pub fn tick(&mut self) {
        let now = Instant::now();
        if !self.test_mode {
            match self.daily_free_period.refresh() {
                Ok(FreePeriodEvent::Started) => {
                    self.free_period_started_pending = true;
                    // A warning for the paused break cycle is no longer relevant
                    // while the daily free period is active.
                    self.pre_break_warning_pending = false;
                    self.pre_break_warning_sent = false;
                }
                Ok(_) => {}
                Err(error) => eprintln!("BreakGuard daily free period: {error}"),
            }
        }
        if !self.test_mode {
            self.stats.roll_day_if_needed();
        }

        if self.is_break_active() {
            if self.break_ends_at.is_some_and(|deadline| now >= deadline) {
                self.finish_break(now);
            }
        } else {
            self.update_schedule(now);
            if let Some(deadline) = self.next_break_at {
                let remaining = deadline.saturating_duration_since(now);
                let warning_lead = if self.test_mode {
                    Duration::from_secs(5)
                } else {
                    Duration::from_secs((self.active.warning_minutes as u64) * 60)
                };
                let free_period_precedes_deadline = self.daily_free_period.will_start_before_deadline(Local::now(), remaining);
                if warning_lead > Duration::ZERO
                    && !self.pre_break_warning_sent
                    && !free_period_precedes_deadline
                    && remaining > Duration::ZERO
                    && remaining <= warning_lead
                {
                    self.pre_break_warning_sent = true;
                    self.pre_break_warning_pending = true;
                }
                if now >= deadline {
                    self.begin_break(now);
                }
            }
            if self.phase == Phase::Countdown {
                self.stats.focus_seconds = self.stats.focus_seconds.saturating_add(1);
            }
        }

        if !self.test_mode && now.duration_since(self.last_stats_save) >= Duration::from_secs(30) {
            let _ = self.stats.save();
            self.last_stats_save = now;
        }
    }

    fn finish_break(&mut self, now: Instant) {
        self.break_ends_at = None;
        if self.test_mode {
            self.next_break_at = None;
            self.phase = Phase::Waiting;
            self.should_quit = true;
            return;
        }
        self.stats.breaks_completed = self.stats.breaks_completed.saturating_add(1);
        // This is the point where queued mode/interval/duration preferences
        // become active, matching the user's requested next-cycle behavior.
        self.active = self.selected.clone();
        if self.active.mode != EnforcementMode::Manual {
            self.manual_session_active = false;
        }
        self.begin_cycle(now, None);
        let _ = self.stats.save();
    }

    fn begin_cycle(&mut self, now: Instant, remaining: Option<Duration>) {
        self.next_break_at = None;
        self.pre_break_warning_pending = false;
        self.pre_break_warning_sent = false;
        if self.test_mode {
            self.next_break_at = Some(now + Duration::from_secs(10));
            self.phase = Phase::Countdown;
            return;
        }
        if !self.mode_allows_enforcement(now) {
            // Preserve the remaining countdown while waiting for a scheduled window
            // or for a manual session to become active again.
            self.held_remaining = remaining;
            self.phase = Phase::Waiting;
            return;
        }
        let delay = remaining.unwrap_or_else(|| Duration::from_secs((self.active.interval_minutes * 60) as u64));
        self.next_break_at = Some(now + delay);
        self.phase = Phase::Countdown;
    }

    fn update_schedule(&mut self, now: Instant) {
        if self.mode_allows_enforcement(now) {
            if self.next_break_at.is_none() {
                let delay = self.held_remaining.take().unwrap_or_else(|| Duration::from_secs((self.active.interval_minutes * 60) as u64));
                self.next_break_at = Some(now + delay);
                // A scheduled-hours window can temporarily suspend a cycle.
                // When its countdown resumes, allow a fresh configured advance warning
                // for the preserved remaining time rather than carrying a stale
                // warning flag from the previous active window.
                self.pre_break_warning_pending = false;
                self.pre_break_warning_sent = false;
            }
            self.phase = Phase::Countdown;
        } else {
            if let Some(deadline) = self.next_break_at.take() {
                self.held_remaining = Some(deadline.saturating_duration_since(now));
            }
            self.phase = Phase::Waiting;
        }
    }

    fn mode_allows_enforcement(&self, _now: Instant) -> bool {
        if self.daily_free_period.is_active() { return false; }
        match self.active.mode {
            EnforcementMode::Always => true,
            EnforcementMode::Manual => self.manual_session_active,
            EnforcementMode::Scheduled => {
                let time = Local::now().time();
                let now_min = time.hour() * 60 + time.minute();
                is_within_schedule_window(self.active.start_minute, self.active.end_minute, now_min)
            }
        }
    }

    fn begin_break(&mut self, now: Instant) {
        self.next_break_at = None;
        self.pre_break_warning_pending = false;
        self.phase = Phase::Break;
        let duration = if self.test_mode { 20 } else { self.active.break_minutes * 60 };
        self.break_ends_at = Some(now + Duration::from_secs(duration as u64));
    }

    fn store_remaining_and_clear_deadline(&mut self, now: Instant) {
        if let Some(deadline) = self.next_break_at.take() {
            self.held_remaining = Some(deadline.saturating_duration_since(now));
        }
    }

    pub fn countdown_seconds(&self) -> Option<u64> {
        if self.is_break_active() {
            return self.break_ends_at.map(|d| d.saturating_duration_since(Instant::now()).as_secs());
        }
        self.next_break_at.map(|d| d.saturating_duration_since(Instant::now()).as_secs())
    }

    pub fn break_remaining_seconds(&self) -> u64 {
        self.break_ends_at.map(|d| d.saturating_duration_since(Instant::now()).as_secs()).unwrap_or(0)
    }

    pub fn status_text(&self) -> &'static str {
        if self.is_break_active() { return "Break in progress"; }
        if self.free_period_is_active() { return "Your daily free period is active"; }
        match self.phase {
            Phase::Countdown => "Your next break is scheduled",
            Phase::Waiting => match self.active.mode {
                EnforcementMode::Scheduled => "Outside scheduled hours",
                EnforcementMode::Manual => "Start a manual session to begin",
                EnforcementMode::Always => "Waiting to schedule",
            },
            Phase::Break => "Break in progress",
        }
    }
}

/// Whether a local minute-of-day is inside the configured enforcement window.
/// Equal endpoints intentionally mean an all-day schedule; overnight windows
/// (for example 22:00–06:00) cross midnight.
fn is_within_schedule_window(start_minute: u32, end_minute: u32, now_minute: u32) -> bool {
    let start = start_minute.min(1439);
    let end = end_minute.min(1439);
    let now = now_minute.min(1439);
    if start == end {
        true
    } else if start < end {
        now >= start && now < end
    } else {
        now >= start || now < end
    }
}

fn same_schedule(a: &AppConfig, b: &AppConfig) -> bool {
    a.interval_minutes == b.interval_minutes && a.break_minutes == b.break_minutes
        && a.mode == b.mode && a.start_minute == b.start_minute && a.end_minute == b.end_minute
        && a.warning_minutes == b.warning_minutes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;

    #[test]
    fn active_daily_free_period_suspends_enforcement_and_manual_break_start() {
        use crate::free_period::DailyFreePeriod;
        use chrono::{NaiveDate, TimeZone};
        let mut scheduler = Scheduler::new(AppConfig::default(), false);
        let mut free = DailyFreePeriod::in_memory();
        let date = "2026-11-27";
        let booking_now = Local.from_local_datetime(&NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap().and_hms_opt(15, 0, 0).unwrap()).single().unwrap();
        free.schedule_or_reschedule(18 * 60, 60, booking_now).unwrap();
        let start = Local.from_local_datetime(&NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap().and_hms_opt(18, 0, 0).unwrap()).single().unwrap();
        free.refresh_at(start).unwrap();
        scheduler.daily_free_period = free;
        assert!(scheduler.free_period_is_active());
        assert!(!scheduler.mode_allows_enforcement(Instant::now()));
        assert!(!scheduler.start_break_now());
    }

    #[test]
    fn test_mode_exit_does_not_pollute_daily_statistics() {
        let mut scheduler = Scheduler::new(AppConfig::default(), true);
        let completed_before = scheduler.stats.breaks_completed;
        scheduler.begin_break(Instant::now());
        scheduler.finish_break(Instant::now());
        assert!(scheduler.should_quit);
        assert_eq!(scheduler.stats.breaks_completed, completed_before);
    }

    #[test]
    fn settings_snapshot_is_not_changed_by_editing_selected_preferences() {
        let mut scheduler = Scheduler::new(AppConfig::default(), false);
        let old_deadline = scheduler.next_break_at;
        let mut changed = scheduler.selected.clone();
        changed.interval_minutes = 40;
        changed.break_minutes = 10;
        scheduler.selected = changed;
        assert_eq!(scheduler.active.interval_minutes, 25);
        assert_eq!(scheduler.active.break_minutes, 5);
        assert_eq!(scheduler.next_break_at, old_deadline);
    }

    #[test]
    fn queued_settings_become_active_after_the_upcoming_break_ends() {
        let mut scheduler = Scheduler::new(AppConfig::default(), false);
        let mut selected = scheduler.selected.clone();
        selected.interval_minutes = 40;
        selected.break_minutes = 10;
        selected.warning_minutes = 5;
        scheduler.selected = selected;

        assert_eq!(scheduler.active.interval_minutes, 25);
        assert_eq!(scheduler.active.break_minutes, 5);
        assert_eq!(scheduler.active.warning_minutes, 1);
        assert!(scheduler.config_is_pending());

        let now = Instant::now();
        scheduler.begin_break(now);
        assert_eq!(scheduler.break_ends_at.unwrap().duration_since(now).as_secs(), 300);
        assert_eq!(scheduler.active_break_length(), 5);

        scheduler.finish_break(now);
        assert_eq!(scheduler.active.interval_minutes, 40);
        assert_eq!(scheduler.active.break_minutes, 10);
        assert_eq!(scheduler.active.warning_minutes, 5);
        assert!(!scheduler.config_is_pending());
        assert_eq!(scheduler.phase, Phase::Countdown);
    }

    #[test]
    fn held_time_is_preserved_until_manual_session_starts() {
        let mut scheduler = Scheduler::new(AppConfig::default(), false);
        scheduler.active.mode = EnforcementMode::Manual;
        scheduler.manual_session_active = false;
        let remaining = Duration::from_secs(73);
        let now = Instant::now();

        scheduler.begin_cycle(now, Some(remaining));
        assert_eq!(scheduler.phase, Phase::Waiting);
        assert_eq!(scheduler.next_break_at, None);
        assert_eq!(scheduler.held_remaining, Some(remaining));

        scheduler.manual_session_active = true;
        scheduler.update_schedule(now + Duration::from_secs(1));
        assert_eq!(scheduler.phase, Phase::Countdown);
        assert_eq!(scheduler.next_break_at, Some(now + Duration::from_secs(74)));
    }

    #[test]
    fn starting_manual_session_restores_preserved_countdown() {
        let mut config = AppConfig::default();
        config.mode = EnforcementMode::Manual;
        let mut scheduler = Scheduler::new(config, false);
        let remaining = Duration::from_secs(73);

        // In Manual mode, a cycle started before the session is active is held.
        scheduler.begin_cycle(Instant::now(), Some(remaining));
        assert_eq!(scheduler.held_remaining, Some(remaining));
        assert_eq!(scheduler.next_break_at, None);

        // Capture the time immediately before and after starting the session.
        let before_start = Instant::now();
        scheduler.start_manual_session();
        let after_start = Instant::now();

        let deadline = scheduler.next_break_at.expect(
            "manual session should resume the countdown"
        );

        assert_eq!(scheduler.phase, Phase::Countdown);

        // The deadline must be within the time window of the function call.
        assert!(deadline >= before_start + remaining);
        assert!(deadline <= after_start + remaining);
        assert!(deadline > after_start);

        assert_eq!(scheduler.held_remaining, None);
    }

    #[test]
    fn stopping_manual_session_preserves_remaining_time() {
        let mut config = AppConfig::default();
        config.mode = EnforcementMode::Manual;
        let mut scheduler = Scheduler::new(config, false);
        scheduler.start_manual_session();
        assert_eq!(scheduler.phase, Phase::Countdown);
        scheduler.stop_manual_session();
        assert_eq!(scheduler.phase, Phase::Waiting);
        assert!(!scheduler.manual_session_active);
        assert!(scheduler.next_break_at.is_none());
        assert!(scheduler.held_remaining.is_some());
    }
    #[test]
    fn scheduled_window_uses_start_inclusive_and_end_exclusive_boundaries() {
        // 08:00 inclusive, 22:00 exclusive.
        assert!(!is_within_schedule_window(480, 1320, 479));
        assert!(is_within_schedule_window(480, 1320, 480));
        assert!(is_within_schedule_window(480, 1320, 1319));
        assert!(!is_within_schedule_window(480, 1320, 1320));
    }

    #[test]
    fn scheduled_window_supports_overnight_ranges() {
        // 22:00–06:00 crosses midnight.
        assert!(!is_within_schedule_window(1320, 360, 1319));
        assert!(is_within_schedule_window(1320, 360, 1320));
        assert!(is_within_schedule_window(1320, 360, 1439));
        assert!(is_within_schedule_window(1320, 360, 0));
        assert!(is_within_schedule_window(1320, 360, 359));
        assert!(!is_within_schedule_window(1320, 360, 360));
    }

    #[test]
    fn equal_schedule_endpoints_mean_all_day() {
        assert!(is_within_schedule_window(600, 600, 0));
        assert!(is_within_schedule_window(600, 600, 600));
        assert!(is_within_schedule_window(600, 600, 1439));
    }

    #[test]
    fn visual_preferences_do_not_mark_schedule_as_pending() {
        let mut scheduler = Scheduler::new(AppConfig::default(), false);
        let mut selected = scheduler.selected.clone();
        selected.accent = "blue".into();
        selected.quiet_mode = true;
        assert!(same_schedule(&scheduler.active, &selected));
        scheduler.active.accent = selected.accent.clone();
        scheduler.active.quiet_mode = selected.quiet_mode;
        scheduler.selected = selected;
        assert!(!scheduler.config_is_pending());
    }

    #[test]
    fn every_schedule_field_participates_in_pending_comparison() {
        let base = AppConfig::default();
        let mut changed = base.clone();
        changed.interval_minutes = 30;
        assert!(!same_schedule(&base, &changed));
        changed = base.clone(); changed.break_minutes = 10;
        assert!(!same_schedule(&base, &changed));
        changed = base.clone(); changed.mode = EnforcementMode::Manual;
        assert!(!same_schedule(&base, &changed));
        changed = base.clone(); changed.start_minute = 540;
        assert!(!same_schedule(&base, &changed));
        changed = base.clone(); changed.end_minute = 1260;
        assert!(!same_schedule(&base, &changed));
        changed = base.clone(); changed.warning_minutes = 5;
        assert!(!same_schedule(&base, &changed));
    }

    #[test]
    fn ending_a_break_increments_statistics_and_starts_the_next_cycle() {
        let mut scheduler = Scheduler::new(AppConfig::default(), false);
        let completed_before = scheduler.stats.breaks_completed;
        scheduler.begin_break(Instant::now());
        scheduler.finish_break(Instant::now());
        assert_eq!(scheduler.stats.breaks_completed, completed_before.saturating_add(1));
        assert_eq!(scheduler.phase, Phase::Countdown);
        assert!(!scheduler.is_break_active());
        assert!(scheduler.next_break_at.is_some());
    }

    #[test]
    fn pre_break_warning_uses_the_selected_five_minute_lead() {
        let mut config = AppConfig::default();
        config.warning_minutes = 5;
        let mut scheduler = Scheduler::new(config, false);
        scheduler.next_break_at = Some(Instant::now() + Duration::from_secs(299));
        scheduler.phase = Phase::Countdown;
        scheduler.tick();
        assert!(scheduler.take_pre_break_warning());
        assert!(!scheduler.take_pre_break_warning());
    }

    #[test]
    fn pre_break_warning_does_not_fire_before_configured_threshold() {
        let mut config = AppConfig::default();
        config.warning_minutes = 5;
        let mut scheduler = Scheduler::new(config, false);
        scheduler.next_break_at = Some(Instant::now() + Duration::from_secs(301));
        scheduler.phase = Phase::Countdown;
        scheduler.tick();
        assert!(!scheduler.take_pre_break_warning());
    }

    #[test]
    fn zero_warning_minutes_disables_normal_advance_warning() {
        let mut config = AppConfig::default();
        config.warning_minutes = 0;
        let mut scheduler = Scheduler::new(config, false);
        scheduler.next_break_at = Some(Instant::now() + Duration::from_secs(30));
        scheduler.phase = Phase::Countdown;
        scheduler.tick();
        assert!(!scheduler.take_pre_break_warning());
    }

    #[test]
    fn pre_break_warning_fires_once_at_sixty_seconds() {
        let mut scheduler = Scheduler::new(AppConfig::default(), false);
        scheduler.next_break_at = Some(Instant::now() + Duration::from_secs(59));
        scheduler.phase = Phase::Countdown;
        scheduler.tick();
        assert!(scheduler.take_pre_break_warning());
        assert!(!scheduler.take_pre_break_warning());
    }

    #[test]
    fn pre_break_warning_does_not_fire_before_one_minute_default_threshold() {
        let mut scheduler = Scheduler::new(AppConfig::default(), false);
        scheduler.next_break_at = Some(Instant::now() + Duration::from_secs(61));
        scheduler.phase = Phase::Countdown;
        scheduler.tick();
        assert!(!scheduler.take_pre_break_warning());
    }
    #[test]
    fn resumed_scheduled_countdown_rearms_the_configured_warning() {
        let mut config = AppConfig::default();
        config.mode = EnforcementMode::Scheduled;
        // Equal endpoints mean an all-day schedule, making this transition deterministic.
        config.start_minute = 600;
        config.end_minute = 600;
        let mut scheduler = Scheduler::new(config, false);
        scheduler.next_break_at = None;
        scheduler.held_remaining = Some(Duration::from_secs(30));
        scheduler.pre_break_warning_sent = true;
        scheduler.pre_break_warning_pending = true;

        scheduler.update_schedule(Instant::now());

        assert_eq!(scheduler.phase, Phase::Countdown);
        assert!(scheduler.next_break_at.is_some());
        assert!(!scheduler.pre_break_warning_sent);
        assert!(!scheduler.pre_break_warning_pending);
    }

    #[test]
    fn new_cycle_resets_the_configured_warning() {
        let mut scheduler = Scheduler::new(AppConfig::default(), false);
        scheduler.next_break_at = Some(Instant::now() + Duration::from_secs(30));
        scheduler.phase = Phase::Countdown;
        scheduler.tick();
        assert!(scheduler.take_pre_break_warning());
        scheduler.begin_break(Instant::now());
        scheduler.finish_break(Instant::now());
        scheduler.next_break_at = Some(Instant::now() + Duration::from_secs(30));
        scheduler.phase = Phase::Countdown;
        scheduler.tick();
        assert!(scheduler.take_pre_break_warning());
    }

    #[test]
    fn test_mode_warning_uses_short_five_second_lead_in() {
        let mut scheduler = Scheduler::new(AppConfig::default(), true);
        scheduler.next_break_at = Some(Instant::now() + Duration::from_secs(4));
        scheduler.phase = Phase::Countdown;
        scheduler.tick();
        assert!(scheduler.take_pre_break_warning());
    }

    #[test]
    fn test_mode_countdown_transitions_to_break_then_quits_after_break() {
        let mut scheduler = Scheduler::new(AppConfig::default(), true);
        scheduler.next_break_at = Some(Instant::now() - Duration::from_secs(1));
        scheduler.tick();
        assert!(scheduler.is_break_active());

        scheduler.break_ends_at = Some(Instant::now() - Duration::from_secs(1));
        scheduler.tick();
        assert!(scheduler.should_quit);
        assert!(!scheduler.is_break_active());
    }

}
