# Changelog

## 2.2.5
- Fixed the missing `std::time::Duration` import in `src/free_period.rs`. The `will_start_before_deadline` method takes the same standard-library `Duration` type supplied by the scheduler.
- Kept `chrono::Duration` aliased to `ChronoDuration` to avoid ambiguity between elapsed-time and calendar-time durations.
- Removed the redundant nested test import. No runtime behaviour or dependencies changed.

## 2.2.4
- Fixed the Daily Free Period start-time editor's Slint element naming. Slint uses `name := LineEdit { ... }` to name an element; it does not support an `id:` property on `LineEdit`.
- Updated the start-time save callback to read `start_time_input.text` from the named element.
- No scheduling behaviour or UI layout was changed.


## 2.2.3
- Added a daily free-period booking, limited to one booking per local calendar day.
- Users can reschedule the start time and change the 1–2 hour duration any number of times before the period begins.
- Once the free period starts, its end time is locked; it cannot be moved, extended, or booked again that day.
- The daily allowance resets at local midnight. A booking missed while BreakGuard is closed is treated as used for that day.
- The booking is persisted in a JSON file under the user's application-data directory, independently of project updates.
- Scheduled blockages and advance warnings are suspended during the free period; a break already in progress is allowed to finish.
- The existing break countdown is held when free time begins and resumes after it ends.
- Improved the Home status detail for a scheduled free period and fixed warning text so it reflects the actual next-break countdown rather than the free-period countdown.
- Corrected the last-minute availability check: a new booking is no longer offered at or after 23:00 when a one-hour slot cannot start in the future.

## 2.2.2
- Removed the user-triggered temporary pause controls from the Home dashboard (Pause 15m, Pause 30m, Pause 1h, and Resume reminders).
- Removed the matching temporary-pause scheduler API and UI callbacks.
- Automatic Scheduled Hours behaviour remains: the countdown is held outside its configured window and resumes with its saved remaining time when the window opens.
- Manual Sessions remain available as an explicit enforcement mode with Start/End session controls.
- Preserved the configurable advance warning and queued-settings behaviour.


## 2.2.1
- Added a configurable save-work warning lead time: Off, 1, 2, 3, or 5 minutes before the next break starts.
- The default remains one minute to preserve existing behaviour.
- The selected warning lead is saved to `breakguard.conf` as `warning_minutes`.
- Warning lead changes are queued with other scheduling preferences and take effect after the active break cycle completes.
- The warning popup, dashboard status detail, and spoken announcement now use the configured duration.
- Added tests for default, parsing, sanitizing, serialization, configured warning thresholds, disabled warnings, and queued activation.

## 2.2.0
- Removed the question/challenge system and introduced a forced full-duration break.
- Added a one-minute advance save-work warning.
