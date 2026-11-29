# BreakGuard 2.2.5

## What changed in 2.2.5 — missing Duration import

- Imported `std::time::Duration` in `src/free_period.rs`, where the `will_start_before_deadline` method accepts the scheduler's remaining-time duration.
- Kept `chrono::Duration` separately aliased as `ChronoDuration` for local date/time arithmetic.
- Removed the now-redundant test-module import; tests use the parent module import.
- No user-visible behaviour or dependency changes.

A native Rust + Slint desktop break reminder for Windows.

## What changed in 2.2.4 — Free-period input compile fix

- Fixed Slint element naming for the Daily Free Period start-time field. The field is now named with Slint `:=` syntax and its text is read through that element name.
- No user-visible behaviour changed.

## What changed in 2.2.3 — Daily Free Period

- Added one scheduled 1–2 hour free period per local calendar day.
- The user can reschedule its start time and change its duration any number of times before it begins.
- Once it starts, the end time is locked. The active period cannot be moved, extended, or booked again that day.
- The daily allowance resets at local midnight. A booking whose full scheduled window passes while BreakGuard is closed is treated as used for that day.
- The booking is stored as a small JSON file in the user's application-data directory, so replacing the project folder does not reset the allowance.
- Automatic blockages and advance warnings are suspended during the free period. A break already in progress is allowed to finish.
- The existing work-break countdown is held while free time is active and resumes with the saved remaining time after it ends.
- The Home dashboard now explains when a free period is scheduled and avoids showing a misleading break-warning message if free time starts first.
- Fixed a late-night edge case so the scheduler does not offer a new one-hour booking at or after 23:00.

## What is retained from 2.2.2

- Removed user-triggered temporary pause/snooze controls.
- Scheduled Hours still pauses automatically outside the configured window, preserving the remaining countdown.
- Manual Sessions remain available as an explicit enforcement mode.
- Configurable advance warning: Off, 1, 2, 3 or 5 minutes before a break.
- Breaks run for their full configured duration; there is no question/challenge or in-app early-end control.
- The break screen remains a fullscreen timed reminder, not a system-wide input lock.

## Build

Rust 1.95 or newer is required. Open the folder containing `Cargo.toml` in VS Code, then run:

```powershell
cargo run
```

Test mode starts a short demonstration cycle:

```powershell
cargo run -- --test
```

Test the Windows spoken advance warning:

```powershell
cargo run -- --test-warning
```

## Daily Free Period

Open **Settings → Daily Free Time**. Choose a future start time (type it, then pick AM or PM) and one of these durations: 60, 75, 90, 105 or 120 minutes.

You can move the start time or change the duration any number of times before the period begins. Once it starts, the end time is fixed and the controls are disabled. After it ends—or if the whole booking is missed while the app is closed—the daily allowance remains used until local midnight.

During the free period, automatic blockages and advance warnings are suspended. A break that was already in progress is allowed to finish. The existing work-break countdown is preserved and resumes after the free period ends. The period must finish by midnight; bookings cannot cross into the next local day.

The booking is persisted to `daily_free_period.json` under the current user's application-data directory (on Windows, `%APPDATA%\BreakGuard\`). This file is separate from the project folder and survives project updates.

## Sleep / wake limitation

Windows sleep/resume event handling is not yet implemented. The free-period start and end use local wall-clock time. The separately requested pause-on-sleep countdown policy remains a future reliability improvement; do not assume the work countdown pauses during sleep in this version.

## Existing configuration

Existing `breakguard.conf` files remain compatible. `warning_minutes` defaults to 1 when missing; set it to 0 to disable advance warnings. Other settings remain in `breakguard.conf` beside the executable.
