use std::{cell::RefCell, rc::Rc, time::{Duration, Instant}};

use chrono::Local;
use slint::{ComponentHandle, SharedString, Timer, TimerMode};

use crate::{
    config::{self, AppConfig, EnforcementMode},
    free_period::{DailyFreePeriod, FreePeriodStatus, ALLOWED_DURATIONS},
    scheduler::Scheduler,
    voice,
};

slint::include_modules!();

struct Controller {
    scheduler: Scheduler,
    notice: String,
    free_period_notice: String,
    free_period_start_time: String,
    free_period_start_period: String,
    free_period_duration: i32,
    free_period_draft_date: String,
    test_mode: bool,
}

impl Controller {
    fn new(test_mode: bool) -> Self {
        let config = config::load();
        let scheduler = Scheduler::new(config, test_mode);
        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();
        let start_minute = scheduler.free_period_start_minute()
            .or_else(|| DailyFreePeriod::suggested_start_minute(Local::now()))
            .unwrap_or(18 * 60);
        let duration = scheduler.free_period_duration_minutes().unwrap_or(60) as i32;
        let (start_text, start_period) = clock_parts(start_minute);
        Self {
            scheduler,
            notice: String::new(),
            free_period_notice: String::new(),
            free_period_start_time: start_text,
            free_period_start_period: start_period.to_string(),
            free_period_duration: duration,
            free_period_draft_date: today,
            test_mode,
        }
    }

    fn mutate_config(&mut self, update: impl FnOnce(&mut AppConfig)) {
        let mut cfg = self.scheduler.selected_config().clone();
        update(&mut cfg);
        match self.scheduler.change_config(cfg) {
            Ok(()) => self.notice.clear(),
            Err(error) => self.notice = error,
        }
    }

    // Schedule LineEdits are updated on page entry and after a committed edit,
    // not on every one-second timer refresh (which could interrupt typing).
    fn sync_schedule_time_fields(&self, window: &MainWindow) {
        let selected = self.scheduler.selected_config();
        let (start_text, start_period) = clock_parts(selected.start_minute);
        let (end_text, end_period) = clock_parts(selected.end_minute);
        window.set_start_time(start_text.into());
        window.set_start_period(start_period.into());
        window.set_end_time(end_text.into());
        window.set_end_period(end_period.into());
    }

    fn sync_free_period_fields(&mut self, window: &MainWindow) {
        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();
        if self.free_period_draft_date != today {
            self.free_period_draft_date = today;
            let start = self.scheduler.free_period_start_minute()
                .or_else(|| DailyFreePeriod::suggested_start_minute(Local::now()))
                .unwrap_or(18 * 60);
            let (start_text, start_period) = clock_parts(start);
            self.free_period_start_time = start_text;
            self.free_period_start_period = start_period.to_string();
            self.free_period_duration = self.scheduler.free_period_duration_minutes().unwrap_or(60) as i32;
        }
        window.set_free_period_start_time(self.free_period_start_time.clone().into());
        window.set_free_period_start_period(self.free_period_start_period.clone().into());
        window.set_free_period_duration(self.free_period_duration);
    }

    fn refresh_free_period_fields_if_new_day(&mut self, window: &MainWindow) {
        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();
        if self.free_period_draft_date != today {
            self.sync_free_period_fields(window);
        }
    }

    fn change_free_period_start_time(&mut self, value: &str, period: &str) {
        if self.test_mode || !self.scheduler.free_period_can_edit() { return; }
        self.free_period_start_time = value.to_string();
        // Keep the AM/PM label in step with what was typed (e.g. "13:30" means PM).
        self.free_period_start_period = match parse_time_of_day(value, period) {
            Some(minutes) => clock_parts(minutes).1.to_string(),
            None => normalize_period(period).to_string(),
        };
        self.free_period_notice.clear();
    }

    fn select_free_period_duration(&mut self, minutes: i32) {
        if self.test_mode || !self.scheduler.free_period_can_edit()
            || !ALLOWED_DURATIONS.contains(&(minutes as u32)) { return; }
        self.free_period_duration = minutes;
        self.free_period_notice.clear();
    }

    fn save_free_period(&mut self) {
        if self.test_mode { return; }
        let Some(start_minute) = parse_time_of_day(&self.free_period_start_time, &self.free_period_start_period) else {
            self.free_period_notice = "Enter a start time like 7:30 and choose AM or PM.".into();
            return;
        };
        match self.scheduler.schedule_or_reschedule_free_period(start_minute, self.free_period_duration as u32) {
            Ok(rescheduled) => {
                self.free_period_notice = if rescheduled {
                    "Your free period has been rescheduled. You can move it again until it starts.".into()
                } else {
                    "Your daily free period is scheduled. You can reschedule it until it starts.".into()
                };
            }
            Err(error) => self.free_period_notice = error,
        }
    }

    fn select_interval(&mut self, minutes: i32) {
        let allowed = [10, 15, 20, 25, 30, 35, 40, 45];
        if self.test_mode || !allowed.contains(&minutes) { return; }
        self.mutate_config(|cfg| cfg.interval_minutes = minutes as u32);
    }

    fn select_break_length(&mut self, minutes: i32) {
        if self.test_mode || ![5, 10, 15].contains(&minutes) { return; }
        self.mutate_config(|cfg| cfg.break_minutes = minutes as u32);
    }

    fn select_warning_minutes(&mut self, minutes: i32) {
        if self.test_mode || ![0, 1, 2, 3, 5].contains(&minutes) { return; }
        self.mutate_config(|cfg| cfg.warning_minutes = minutes as u32);
    }


    fn select_mode(&mut self, mode: &str) {
        if self.test_mode { return; }
        self.mutate_config(|cfg| cfg.mode = EnforcementMode::from_str(mode));
    }

    fn set_start_time(&mut self, value: &str, period: &str) {
        let Some(minutes) = parse_time_of_day(value, period) else {
            self.notice = "Enter a time like 8:30 and choose AM or PM.".into();
            return;
        };
        self.mutate_config(|cfg| cfg.start_minute = minutes);
    }

    fn set_end_time(&mut self, value: &str, period: &str) {
        let Some(minutes) = parse_time_of_day(value, period) else {
            self.notice = "Enter a time like 8:30 and choose AM or PM.".into();
            return;
        };
        self.mutate_config(|cfg| cfg.end_minute = minutes);
    }

    fn update_quiet_mode(&mut self) {
        let current = self.scheduler.selected_config().quiet_mode;
        self.mutate_config(|cfg| cfg.quiet_mode = !current);
    }

    fn set_accent(&mut self, value: &str) {
        let value = match value { "blue" | "violet" => value.to_string(), _ => "green".to_string() };
        self.mutate_config(|cfg| cfg.accent = value);
    }

    fn sync(&self, window: &MainWindow) {
        let scheduler = &self.scheduler;
        let selected = scheduler.selected_config();
        let active = scheduler.active_config();
        let break_active = scheduler.is_break_active();
        let free_period_active = scheduler.free_period_is_active();
        let remaining_option = if free_period_active {
            scheduler.free_period_remaining_seconds()
        } else {
            scheduler.countdown_seconds()
        };
        let remaining = remaining_option.unwrap_or(0);
        let total = if free_period_active {
            (scheduler.free_period_duration_minutes().unwrap_or(60) as u64 * 60).max(1)
        } else if break_active {
            (scheduler.active_break_length() as u64 * 60).max(1)
        } else {
            (scheduler.active_interval() as u64 * 60).max(1)
        };
        let progress = if remaining_option.is_some() {
            ((remaining as f32) / (total as f32)).clamp(0.0, 1.0)
        } else { 0.0 };
        let countdown_text = if remaining_option.is_some() {
            format_duration(remaining)
        } else {
            "—".to_string()
        };
        let progress_label = if free_period_active {
            "Daily free period ends in"
        } else if remaining_option.is_some() {
            "Time until your next break"
        } else {
            "No active countdown"
        };
        let title = match window.get_current_page().as_str() {
            "settings" if window.get_settings_section().as_str() == "free-time" => "Daily Free Period",
            "settings" => "Settings",
            "statistics" => "Activity",
            _ => "Good evening",
        };
        let status_text = if !self.notice.is_empty() { self.notice.as_str() } else if free_period_active { "Your daily free period is active" } else { scheduler.status_text() };
        let active_warning_minutes = scheduler.active_warning_minutes();
        let warning_lead_seconds = if self.test_mode { 5 } else { active_warning_minutes * 60 };
        // The dashboard's main countdown switches to the free-period timer
        // while that period is active. Advance-warning copy must instead use
        // the actual break deadline, and must be suppressed if a pending free
        // period starts before that deadline (the scheduler applies the same rule).
        let break_remaining = scheduler.countdown_seconds();
        let free_period_precedes_break = break_remaining.is_some_and(|seconds| {
            scheduler.daily_free_period.will_start_before_deadline(
                Local::now(),
                Duration::from_secs(seconds),
            )
        });
        let warning_due_soon = !break_active && !free_period_active
            && !free_period_precedes_break
            && warning_lead_seconds > 0
            && break_remaining.is_some_and(|seconds| seconds <= warning_lead_seconds as u64);
        let status_detail = if free_period_active {
            format!("No scheduled blockages during your free period. Normal reminders resume at {}.", scheduler.free_period_end_time_label().unwrap_or_else(|| "the scheduled end time".into()))
        } else if scheduler.free_period_status() == FreePeriodStatus::Scheduled {
            let start = scheduler.free_period_start_minute().map(format_clock_label).unwrap_or_else(|| "later today".into());
            format!("Daily free time is scheduled for {start}. Your current break countdown will pause while it is active and resume afterward.")
        } else if self.test_mode {
            "Test mode: a warning appears 5 seconds before a 20-second demo break.".to_string()
        } else if warning_due_soon {
            let amount = if active_warning_minutes == 1 { "1 minute".to_string() } else { format!("{active_warning_minutes} minutes") };
            format!("Your break begins in {amount}. Save your work now.")
        } else if !self.notice.is_empty() {
            "Your last settings change was not saved.".to_string()
        } else if scheduler.config_is_pending() {
            "Saved changes are queued and will take effect after the upcoming break ends.".to_string()
        } else if active.mode == EnforcementMode::Scheduled && scheduler.phase == crate::scheduler::Phase::Waiting {
            "Break reminders will start when your scheduled hours begin.".to_string()
        } else if active.mode == EnforcementMode::Manual && !scheduler.manual_session_active {
            "Start a manual session whenever you want reminders to begin.".to_string()
        } else {
            "Your schedule is running quietly in the background.".to_string()
        };
        let warning_label = match selected.warning_minutes {
            0 => "Advance warning is off".to_string(),
            1 => "Save-work warning: 1 minute before each break".to_string(),
            minutes => format!("Save-work warning: {minutes} minutes before each break"),
        };

        window.set_page_title(title.into());
        window.set_countdown(countdown_text.into());
        window.set_progress_label(progress_label.into());
        window.set_status_text(status_text.into());
        window.set_status_detail(status_detail.into());
        window.set_mode_label(selected.mode.label().into());
        window.set_active_mode_label(active.mode.label().into());
        window.set_interval_label(format!("Every {} minutes", scheduler.active_interval()).into());
        window.set_break_label(format!("{} minute break", scheduler.active_break_length()).into());
        window.set_countdown_progress(progress);
        window.set_interval_minutes(selected.interval_minutes as i32);
        window.set_break_minutes(selected.break_minutes as i32);
        window.set_warning_minutes(selected.warning_minutes as i32);
        window.set_warning_label(warning_label.into());
        window.set_active_interval_minutes(scheduler.active_interval() as i32);
        window.set_active_break_minutes(scheduler.active_break_length() as i32);
        window.set_enforcement_mode(selected.mode.as_str().into());
        window.set_manual_session_active(scheduler.manual_session_active);
        window.set_config_pending(scheduler.config_is_pending());
        window.set_focus_today(format_focus(scheduler.stats.focus_seconds).into());
        window.set_breaks_today(scheduler.stats.breaks_completed.to_string().into());
        window.set_accent_name(selected.accent.as_str().into());
        window.set_accent_color(accent_color(&selected.accent));
        window.set_quiet_mode(selected.quiet_mode);
        window.set_test_mode(self.test_mode);

        let free_status = scheduler.free_period_status();
        let free_start = scheduler.free_period_start_minute().map(format_clock_label);
        let free_end = scheduler.free_period_end_time_label().unwrap_or_default();
        let (free_status_label, free_detail) = match free_status {
            FreePeriodStatus::Available if self.test_mode || !scheduler.free_period_can_edit() => (
                "No time left today".to_string(),
                "A free period must start later today and finish by midnight. Your next daily allowance becomes available after local midnight.".to_string(),
            ),
            FreePeriodStatus::Available => (
                "Available today".to_string(),
                "You can schedule one uninterrupted free period of 1–2 hours. You may reschedule it until it begins.".to_string(),
            ),
            FreePeriodStatus::Scheduled => (
                format!("Scheduled for {}", free_start.clone().unwrap_or_else(|| "today".into())),
                format!("Your free period is booked and ends at {free_end}. You can change its start time or duration until it begins."),
            ),
            FreePeriodStatus::Active => (
                "Free period in progress".to_string(),
                format!("Your free period is locked and ends at {free_end}. It cannot be moved or extended."),
            ),
            FreePeriodStatus::Used => (
                "Used today".to_string(),
                "Today's free period has ended or its scheduled time passed. A new booking is available after local midnight.".to_string(),
            ),
        };
        window.set_free_period_status(free_status_label.into());
        window.set_free_period_detail(free_detail.into());
        window.set_free_period_end_time(free_end.into());
        window.set_free_period_notice(self.free_period_notice.clone().into());
        window.set_free_period_can_edit(scheduler.free_period_can_edit() && !self.test_mode);
        window.set_free_period_has_booking(free_status != FreePeriodStatus::Available);
        window.set_free_period_active(free_status == FreePeriodStatus::Active);
        window.set_free_period_used(free_status == FreePeriodStatus::Used);
        // Once a booking has started or been consumed, display its persisted
        // values rather than any unsaved draft that may have been in the form.
        if matches!(free_status, FreePeriodStatus::Active | FreePeriodStatus::Used) {
            if let Some(start) = scheduler.free_period_start_minute() {
                let (start_text, start_period) = clock_parts(start);
                window.set_free_period_start_time(start_text.into());
                window.set_free_period_start_period(start_period.into());
            }
            window.set_free_period_duration(scheduler.free_period_duration_minutes().unwrap_or(60) as i32);
        } else {
            window.set_free_period_duration(self.free_period_duration);
        }
    }

    fn sync_break(&self, window: &BreakWindow) {
        window.set_remaining(format_duration(self.scheduler.break_remaining_seconds()).into());
        window.set_accent(accent_color(&self.scheduler.active_config().accent));
    }
}



fn parse_clock(value: &str) -> Option<u32> {
    let (hours, minutes) = value.trim().split_once(':')?;
    let hours = hours.parse::<u32>().ok()?;
    let minutes = minutes.parse::<u32>().ok()?;
    if hours > 23 || minutes > 59 { return None; }
    Some(hours * 60 + minutes)
}

#[cfg_attr(not(test), allow(dead_code))]
fn format_clock(minutes: u32) -> String { format!("{:02}:{:02}", minutes / 60, minutes % 60) }

/// Splits minutes-after-midnight into a 12-hour clock text ("8:05") and "AM"/"PM".
fn clock_parts(minutes: u32) -> (String, &'static str) {
    let hours = (minutes / 60) % 24;
    let period = if hours >= 12 { "PM" } else { "AM" };
    let hour12 = match hours % 12 { 0 => 12, h => h };
    (format!("{}:{:02}", hour12, minutes % 60), period)
}

/// A full 12-hour label such as "8:05 AM", used in status text.
fn format_clock_label(minutes: u32) -> String {
    let (text, period) = clock_parts(minutes);
    format!("{text} {period}")
}

fn normalize_period(period: &str) -> &'static str {
    if period.trim().eq_ignore_ascii_case("pm") { "PM" } else { "AM" }
}

/// Reads a time typed as "h:mm" together with an AM/PM choice. An hour of 13-23
/// (or 0) is taken as 24-hour time, so older habits such as "18:30" still work.
fn parse_time_of_day(text: &str, period: &str) -> Option<u32> {
    let minutes = parse_clock(text)?;
    let (hours, mins) = (minutes / 60, minutes % 60);
    let pm = normalize_period(period) == "PM";
    let hours = match hours {
        0 | 13..=23 => hours,
        12 => if pm { 12 } else { 0 },
        _ => if pm { hours + 12 } else { hours },
    };
    Some(hours * 60 + mins)
}

fn format_duration(seconds: u64) -> String {
    let seconds = seconds.min(99 * 60 * 60 + 59 * 60 + 59);
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn format_focus(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    if hours > 0 { format!("{}h {}m", hours, minutes) } else { format!("{}m", minutes) }
}

fn accent_color(name: &str) -> slint::Color {
    match name {
        "blue" => slint::Color::from_rgb_u8(126, 180, 255),
        "violet" => slint::Color::from_rgb_u8(181, 155, 255),
        _ => slint::Color::from_rgb_u8(120, 231, 126),
    }
}

/// Moves a frameless window by a drag offset given in logical pixels.
fn drag_window_by(win: &slint::Window, dx: f32, dy: f32) {
    if win.is_maximized() { return; }
    let scale = win.scale_factor();
    let pos = win.position();
    win.set_position(slint::PhysicalPosition::new(
        pos.x + (dx * scale).round() as i32,
        pos.y + (dy * scale).round() as i32,
    ));
}

pub fn run(test_mode: bool) -> Result<(), String> {
    #[cfg(windows)]
    let _instance = crate::platform::SingleInstance::acquire()?;

    let window = MainWindow::new().map_err(|e| format!("Could not create the BreakGuard window: {e}"))?;
    let break_window = BreakWindow::new().map_err(|e| format!("Could not create the break window: {e}"))?;
    let warning_window = PreBreakWarningWindow::new().map_err(|e| format!("Could not create the advance warning: {e}"))?;
    let tray = BreakGuardTray::new().map_err(|e| format!("Could not create the BreakGuard tray icon: {e}"))?;
    let controller = Rc::new(RefCell::new(Controller::new(test_mode)));

    // The dashboard and break screen are separate native windows. The dashboard
    // keeps its normal size/maximized state while the dedicated fullscreen
    // break window is shown above it. Closing the dashboard hides it to the tray.
    window.window().on_close_requested(|| slint::CloseRequestResponse::HideWindow);
    // A scheduled break always runs for its full configured duration. The
    // close request is rejected so Alt+F4 or the title-bar button cannot
    // dismiss the timed break early. Windows recovery shortcuts remain intact.
    break_window.window().on_close_requested(|| slint::CloseRequestResponse::KeepWindowShown);
    warning_window.window().on_close_requested(|| slint::CloseRequestResponse::HideWindow);
    {
        let weak_warning = warning_window.as_weak();
        warning_window.on_dismiss(move || {
            if let Some(warning) = weak_warning.upgrade() {
                if let Err(error) = warning.hide() { eprintln!("BreakGuard: could not dismiss warning: {error}"); }
            }
        });
    }

    {
        let weak = window.as_weak();
        let state = controller.clone();
        window.on_navigate(move |page: SharedString| {
            if let Some(w) = weak.upgrade() {
                w.set_current_page(page.clone());
                let title = match page.as_str() {
                    "settings" if w.get_settings_section().as_str() == "free-time" => "Daily Free Period",
                    "settings" => "Settings",
                    "statistics" => "Activity",
                    _ => "Good evening",
                };
                w.set_page_title(title.into());
                let mut state = state.borrow_mut();
                if page.as_str() == "settings" && w.get_settings_section().as_str() == "schedule" { state.sync_schedule_time_fields(&w); }
                if page.as_str() == "settings" && w.get_settings_section().as_str() == "free-time" { state.sync_free_period_fields(&w); }
                state.sync(&w);
            }
        });
    }

    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_select_settings_section(move |section: SharedString| {
            if let Some(w) = weak.upgrade() {
                w.set_settings_section(section.clone());
                let mut state = state.borrow_mut();
                if section.as_str() == "schedule" { state.sync_schedule_time_fields(&w); }
                if section.as_str() == "free-time" { state.sync_free_period_fields(&w); }
                state.sync(&w);
            }
        });
    }

    {
        let weak_dashboard = window.as_weak();
        let weak_break = break_window.as_weak();
        let weak_warning = warning_window.as_weak();
        let state = controller.clone();
        window.on_start_break(move || {
            let started = state.borrow_mut().scheduler.start_break_now();
            if !started {
                if let Some(w) = weak_dashboard.upgrade() { state.borrow().sync(&w); }
                return;
            }
            voice::stop_speech();
            if let Some(warning) = weak_warning.upgrade() { let _ = warning.hide(); }
            if let Some(w) = weak_dashboard.upgrade() { state.borrow().sync(&w); }
            if let Some(b) = weak_break.upgrade() {
                state.borrow().sync_break(&b);
                if let Err(error) = b.show() { eprintln!("BreakGuard: could not show the break window: {error}"); }
            }
        });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_select_interval(move |v| { state.borrow_mut().select_interval(v); if let Some(w) = weak.upgrade() { state.borrow().sync(&w); } });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_select_break_length(move |v| { state.borrow_mut().select_break_length(v); if let Some(w) = weak.upgrade() { state.borrow().sync(&w); } });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_select_warning_minutes(move |v| { state.borrow_mut().select_warning_minutes(v); if let Some(w) = weak.upgrade() { state.borrow().sync(&w); } });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_select_mode(move |v| { state.borrow_mut().select_mode(v.as_str()); if let Some(w) = weak.upgrade() { state.borrow().sync(&w); } });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_change_start_time(move |v, p| {
            let mut state = state.borrow_mut();
            state.set_start_time(v.as_str(), p.as_str());
            if let Some(w) = weak.upgrade() {
                state.sync_schedule_time_fields(&w);
                state.sync(&w);
            }
        });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_change_end_time(move |v, p| {
            let mut state = state.borrow_mut();
            state.set_end_time(v.as_str(), p.as_str());
            if let Some(w) = weak.upgrade() {
                state.sync_schedule_time_fields(&w);
                state.sync(&w);
            }
        });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_start_session(move || { state.borrow_mut().scheduler.start_manual_session(); if let Some(w) = weak.upgrade() { state.borrow().sync(&w); } });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_stop_session(move || { state.borrow_mut().scheduler.stop_manual_session(); if let Some(w) = weak.upgrade() { state.borrow().sync(&w); } });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_select_accent(move |v| { state.borrow_mut().set_accent(v.as_str()); if let Some(w) = weak.upgrade() { state.borrow().sync(&w); } });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_toggle_quiet(move || { state.borrow_mut().update_quiet_mode(); if let Some(w) = weak.upgrade() { state.borrow().sync(&w); } });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_change_free_period_start_time(move |value, period| {
            let mut state = state.borrow_mut();
            state.change_free_period_start_time(value.as_str(), period.as_str());
            if let Some(w) = weak.upgrade() {
                w.set_free_period_start_period(state.free_period_start_period.clone().into());
            }
        });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_select_free_period_duration(move |value| {
            let mut state = state.borrow_mut();
            state.select_free_period_duration(value);
            if let Some(w) = weak.upgrade() { state.sync(&w); }
        });
    }
    {
        let weak = window.as_weak(); let state = controller.clone();
        window.on_save_free_period(move || {
            let mut state = state.borrow_mut();
            state.save_free_period();
            if let Some(w) = weak.upgrade() {
                state.sync_free_period_fields(&w);
                state.sync(&w);
            }
        });
    }
    // The dashboard is frameless, so its title-bar buttons and dragging are handled here.
    {
        let weak = window.as_weak();
        window.on_drag_window(move |dx, dy| {
            if let Some(w) = weak.upgrade() { drag_window_by(w.window(), dx, dy); }
        });
    }
    {
        let weak = warning_window.as_weak();
        warning_window.on_drag_window(move |dx, dy| {
            if let Some(w) = weak.upgrade() { drag_window_by(w.window(), dx, dy); }
        });
    }
    {
        let weak = window.as_weak();
        window.on_minimize_window(move || {
            if let Some(w) = weak.upgrade() { w.window().set_minimized(true); }
        });
    }
    {
        let weak = window.as_weak();
        window.on_toggle_maximize(move || {
            if let Some(w) = weak.upgrade() {
                let win = w.window();
                win.set_maximized(!win.is_maximized());
            }
        });
    }
    {
        // Same behaviour as the old close button: hide to the tray.
        let weak = window.as_weak();
        window.on_close_window(move || {
            if let Some(w) = weak.upgrade() {
                if let Err(error) = w.hide() { eprintln!("BreakGuard: could not hide the dashboard: {error}"); }
            }
        });
    }
    {
        let weak_window = window.as_weak();
        tray.on_show_app(move || {
            if let Some(w) = weak_window.upgrade() {
                if let Err(error) = w.show() { eprintln!("BreakGuard: could not show the dashboard: {error}"); }
            }
        });
    }
    {
        let weak_dashboard = window.as_weak();
        let weak_break = break_window.as_weak();
        let weak_warning = warning_window.as_weak();
        let state = controller.clone();
        tray.on_start_break(move || {
            let started = state.borrow_mut().scheduler.start_break_now();
            if !started { return; }
            voice::stop_speech();
            if let Some(warning) = weak_warning.upgrade() { let _ = warning.hide(); }
            if let Some(w) = weak_dashboard.upgrade() { state.borrow().sync(&w); }
            if let Some(b) = weak_break.upgrade() {
                state.borrow().sync_break(&b);
                if let Err(error) = b.show() { eprintln!("BreakGuard: could not show the break window: {error}"); }
            }
        });
    }
    tray.on_quit_app(|| {
        voice::stop_speech();
        let _ = slint::quit_event_loop();
    });

    {
        let mut controller = controller.borrow_mut();
        controller.sync_schedule_time_fields(&window);
        controller.sync_free_period_fields(&window);
        controller.sync(&window);
    }
    window.show().map_err(|e| format!("Could not show BreakGuard: {e}"))?;
    tray.show().map_err(|e| format!("Could not show the notification-area icon: {e}"))?;

    // Keep timer and warning-window state alive for the lifetime of the event loop.
    // The advance warning is a separate, non-modal always-on-top window. It remains
    // visible even when the main dashboard has been hidden to the system tray.
    let timer = Timer::default();
    let mut warning_hide_at: Option<Instant> = None;
    {
        let weak_window = window.as_weak();
        let weak_break = break_window.as_weak();
        let weak_warning = warning_window.as_weak();
        let weak_tray = tray.as_weak();
        let state = controller.clone();
        timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            let (was_break_active, is_break_active, quit, warning_due, speak_warning, warning_minutes, demo_warning, free_period_started) = {
                let mut controller = state.borrow_mut();
                let was_break_active = controller.scheduler.is_break_active();
                controller.scheduler.tick();
                let is_break_active = controller.scheduler.is_break_active();
                let quit = controller.scheduler.should_quit;
                let warning_due = controller.scheduler.take_pre_break_warning();
                let free_period_started = controller.scheduler.take_free_period_started();
                let warning_minutes = controller.scheduler.active_warning_minutes();
                let demo_warning = controller.test_mode;
                let speak_warning = warning_due && !controller.scheduler.active_config().quiet_mode;
                if let Some(w) = weak_window.upgrade() {
                    if w.get_current_page().as_str() == "settings" && w.get_settings_section().as_str() == "free-time" {
                        controller.refresh_free_period_fields_if_new_day(&w);
                    }
                    controller.sync(&w);
                }
                if let Some(b) = weak_break.upgrade() {
                    if is_break_active { controller.sync_break(&b); }
                }
                (was_break_active, is_break_active, quit, warning_due, speak_warning, warning_minutes, demo_warning, free_period_started)
            };

            if free_period_started {
                voice::stop_speech();
                if let Some(warning) = weak_warning.upgrade() {
                    if let Err(error) = warning.hide() { eprintln!("BreakGuard: could not hide the warning as daily free time began: {error}"); }
                }
                warning_hide_at = None;
            }

            if warning_due {
                if let Some(warning) = weak_warning.upgrade() {
                    // The warning window follows the selected visual accent.
                    let color = state.borrow().scheduler.selected_config().accent.clone();
                    warning.set_accent(accent_color(&color));
                    let (heading, message) = if demo_warning {
                        ("Your demo break starts in 5 seconds".to_string(), "This is a short test warning. Save your work now.".to_string())
                    } else if warning_minutes == 1 {
                        ("Your break starts in 1 minute".to_string(), "Save your work now. BreakGuard will start your scheduled break shortly.".to_string())
                    } else {
                        (format!("Your break starts in {warning_minutes} minutes"), "Save your work now. BreakGuard will start your scheduled break shortly.".to_string())
                    };
                    warning.set_heading_text(heading.into());
                    warning.set_message_text(message.into());
                    if let Err(error) = warning.show() {
                        eprintln!("BreakGuard: could not show the advance warning: {error}");
                    }
                }
                if speak_warning {
                    let result = if demo_warning { voice::speak_demo_warning_async() } else { voice::speak_warning_async(warning_minutes) };
                    if let Err(error) = result {
                        eprintln!("BreakGuard warning audio: {error}");
                    }
                }
                warning_hide_at = Some(Instant::now() + Duration::from_secs(12));
            }

            if warning_hide_at.is_some_and(|deadline| Instant::now() >= deadline) {
                if let Some(warning) = weak_warning.upgrade() {
                    if let Err(error) = warning.hide() {
                        eprintln!("BreakGuard: could not auto-hide the advance warning: {error}");
                    }
                }
                warning_hide_at = None;
            }

            if let Some(b) = weak_break.upgrade() {
                if !was_break_active && is_break_active {
                    voice::stop_speech();
                    if let Some(warning) = weak_warning.upgrade() {
                        if let Err(error) = warning.hide() {
                            eprintln!("BreakGuard: could not hide the save-work warning as the break began: {error}");
                        }
                    }
                    warning_hide_at = None;
                    if let Err(error) = b.show() {
                        eprintln!("BreakGuard: could not show the scheduled break window: {error}");
                    }
                } else if was_break_active && !is_break_active {
                    if let Err(error) = b.hide() {
                        eprintln!("BreakGuard: could not close the completed break window: {error}");
                    }
                }
                if quit {
                    if let Err(error) = b.hide() {
                        eprintln!("BreakGuard: could not hide the break window during shutdown: {error}");
                    }
                }
            }

            if quit {
                voice::stop_speech();
                if let Some(warning) = weak_warning.upgrade() { let _ = warning.hide(); }
                if let Some(t) = weak_tray.upgrade() {
                    if let Err(error) = t.hide() {
                        eprintln!("BreakGuard: could not hide the tray icon during shutdown: {error}");
                    }
                }
                if let Some(w) = weak_window.upgrade() {
                    if let Err(error) = w.hide() {
                        eprintln!("BreakGuard: could not hide the dashboard during shutdown: {error}");
                    }
                }
                let _ = slint::quit_event_loop();
            }
        });
    }

    let result = slint::run_event_loop().map_err(|e| format!("BreakGuard event loop failed: {e}"));
    if !test_mode {
        let _ = controller.borrow().scheduler.stats.save();
    }
    drop(timer);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_parser_accepts_valid_24_hour_time() {
        assert_eq!(parse_clock("08:30"), Some(510));
        assert_eq!(parse_clock("23:59"), Some(1439));
    }
    #[test]
    fn clock_parser_rejects_invalid_time() {
        assert_eq!(parse_clock("24:00"), None);
        assert_eq!(parse_clock("12:60"), None);
        assert_eq!(parse_clock("abc"), None);
    }

    #[test]
    fn clock_parser_trims_whitespace_and_rejects_incomplete_values() {
        assert_eq!(parse_clock(" 7:05 "), Some(425));
        assert_eq!(parse_clock("7"), None);
        assert_eq!(parse_clock("07:"), None);
        assert_eq!(parse_clock(":30"), None);
        assert_eq!(parse_clock("07:05:00"), None);
    }

    #[test]
    fn clock_formatter_uses_zero_padded_twenty_four_hour_time() {
        assert_eq!(format_clock(0), "00:00");
        assert_eq!(format_clock(485), "08:05");
        assert_eq!(format_clock(1439), "23:59");
    }

    #[test]
    fn twelve_hour_parts_cover_midnight_noon_and_evening() {
        assert_eq!(clock_parts(0), ("12:00".to_string(), "AM"));
        assert_eq!(clock_parts(485), ("8:05".to_string(), "AM"));
        assert_eq!(clock_parts(720), ("12:00".to_string(), "PM"));
        assert_eq!(clock_parts(13 * 60 + 30), ("1:30".to_string(), "PM"));
        assert_eq!(clock_parts(1439), ("11:59".to_string(), "PM"));
        assert_eq!(format_clock_label(1320), "10:00 PM");
    }

    #[test]
    fn twelve_hour_parser_applies_am_pm() {
        assert_eq!(parse_time_of_day("8:00", "AM"), Some(480));
        assert_eq!(parse_time_of_day("8:00", "pm"), Some(20 * 60));
        assert_eq!(parse_time_of_day("12:15", "AM"), Some(15));
        assert_eq!(parse_time_of_day("12:15", "PM"), Some(12 * 60 + 15));
        assert_eq!(parse_time_of_day("11:59", "PM"), Some(23 * 60 + 59));
    }

    #[test]
    fn twelve_hour_parser_still_accepts_24_hour_input_and_rejects_junk() {
        assert_eq!(parse_time_of_day("18:30", "AM"), Some(18 * 60 + 30));
        assert_eq!(parse_time_of_day("00:45", "PM"), Some(45));
        assert_eq!(parse_time_of_day("24:00", "AM"), None);
        assert_eq!(parse_time_of_day("8:75", "AM"), None);
        assert_eq!(parse_time_of_day("abc", "AM"), None);
    }

    #[test]
    fn duration_formatter_displays_minutes_and_seconds() {
        assert_eq!(format_duration(0), "00:00");
        assert_eq!(format_duration(65), "01:05");
        assert_eq!(format_duration(3661), "61:01");
    }

    #[test]
    fn focus_formatter_displays_minutes_then_hours_and_minutes() {
        assert_eq!(format_focus(0), "0m");
        assert_eq!(format_focus(3599), "59m");
        assert_eq!(format_focus(3661), "1h 1m");
        assert_eq!(format_focus(7200), "2h 0m");
    }

    #[test]
    fn accent_selection_has_a_safe_green_fallback() {
        assert_eq!(accent_color("green"), slint::Color::from_rgb_u8(120, 231, 126));
        assert_eq!(accent_color("blue"), slint::Color::from_rgb_u8(126, 180, 255));
        assert_eq!(accent_color("violet"), slint::Color::from_rgb_u8(181, 155, 255));
        assert_eq!(accent_color("unknown"), accent_color("green"));
    }
}
