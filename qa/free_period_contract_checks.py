"""Independent source-contract checks for BreakGuard's Daily Free Period.

This is a Python reference-model/packaging check, not an execution of the Rust
implementation. Run with: python qa/free_period_contract_checks.py
"""
from __future__ import annotations
from dataclasses import dataclass
from datetime import datetime, date, time, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo
import json
import unittest

ROOT = Path(__file__).resolve().parents[1]
TZ = ZoneInfo("America/Vancouver")
ALLOWED = {60, 75, 90, 105, 120}

@dataclass
class Booking:
    day: date
    start_minute: int
    duration: int
    status: str = "scheduled"

class FreePeriodModel:
    def __init__(self):
        self.booking: Booking | None = None

    @staticmethod
    def when(day: date, minute: int) -> datetime:
        return datetime.combine(day, time(minute // 60, minute % 60), TZ)

    def refresh(self, now: datetime) -> str:
        b = self.booking
        if b is None:
            return "none"
        if b.day != now.date():
            was_active = b.status == "active"
            self.booking = None
            return "ended" if was_active else "day-reset"
        start = self.when(b.day, b.start_minute)
        end = start + timedelta(minutes=b.duration)
        if b.status == "scheduled" and now >= end:
            b.status = "used"
            return "missed"
        if b.status == "scheduled" and now >= start:
            b.status = "active"
            return "started"
        if b.status == "active" and now >= end:
            b.status = "used"
            return "ended"
        return "none"

    def can_edit(self, now: datetime) -> bool:
        self.refresh(now)
        b = self.booking
        if b is None:
            return now < self.when(now.date(), 23 * 60)
        if b.day != now.date():
            return now < self.when(now.date(), 23 * 60)
        return b.status == "scheduled" and now < self.when(b.day, b.start_minute)

    def schedule(self, start_minute: int, duration: int, now: datetime) -> bool:
        self.refresh(now)
        if duration not in ALLOWED:
            raise ValueError("duration")
        if not 0 <= start_minute <= 1439:
            raise ValueError("start")
        if self.booking and self.booking.day == now.date():
            if self.booking.status == "active":
                raise ValueError("active-locked")
            if self.booking.status == "used":
                raise ValueError("already-used")
            rescheduling = self.booking.status == "scheduled"
        else:
            rescheduling = False
        start = self.when(now.date(), start_minute)
        if start <= now:
            raise ValueError("past")
        end = start + timedelta(minutes=duration)
        if end.date() != now.date() and end.time() != time(0, 0):
            raise ValueError("cross-midnight")
        if end.date() != now.date() and end.time() == time(0, 0):
            pass
        self.booking = Booking(now.date(), start_minute, duration, "scheduled")
        return rescheduling

    def remaining(self, now: datetime) -> int | None:
        b = self.booking
        if not b or b.status != "active" or b.day != now.date():
            return None
        end = self.when(b.day, b.start_minute) + timedelta(minutes=b.duration)
        return max(0, int((end - now).total_seconds()))

    def suppress_warning(self, now: datetime, seconds_to_break: int) -> bool:
        b = self.booking
        if not b or b.day != now.date() or b.status != "scheduled":
            return False
        start = self.when(b.day, b.start_minute)
        return start <= now + timedelta(seconds=seconds_to_break)


def local(day: str, hh: int, mm: int, ss: int = 0) -> datetime:
    return datetime.strptime(day, "%Y-%m-%d").replace(hour=hh, minute=mm, second=ss, tzinfo=TZ)

class FreePeriodModelTests(unittest.TestCase):
    def setUp(self):
        self.m = FreePeriodModel()
        self.now = local("2026-11-27", 15, 0)

    def test_one_booking_can_be_rescheduled_repeatedly_before_start(self):
        self.assertFalse(self.m.schedule(18 * 60, 60, self.now))
        self.assertTrue(self.m.schedule(19 * 60, 75, self.now))
        self.assertTrue(self.m.schedule(20 * 60, 90, self.now))
        self.assertEqual((self.m.booking.start_minute, self.m.booking.duration), (1200, 90))

    def test_can_move_booking_earlier_before_start(self):
        self.m.schedule(20 * 60, 120, self.now)
        self.assertTrue(self.m.schedule(18 * 60, 60, self.now))
        self.assertEqual(self.m.booking.start_minute, 1080)

    def test_cannot_reschedule_after_start(self):
        self.m.schedule(18 * 60, 60, self.now)
        self.assertEqual(self.m.refresh(local("2026-11-27", 18, 0)), "started")
        with self.assertRaisesRegex(ValueError, "active-locked"):
            self.m.schedule(19 * 60, 120, local("2026-11-27", 18, 5))

    def test_active_period_end_time_is_fixed(self):
        self.m.schedule(18 * 60, 90, self.now)
        self.m.refresh(local("2026-11-27", 18, 0))
        self.assertEqual(self.m.remaining(local("2026-11-27", 18, 30)), 3600)
        self.assertEqual(self.m.remaining(local("2026-11-27", 19, 29)), 60)

    def test_period_ends_on_its_original_end(self):
        self.m.schedule(18 * 60, 60, self.now)
        self.m.refresh(local("2026-11-27", 18, 0))
        self.assertEqual(self.m.refresh(local("2026-11-27", 19, 0)), "ended")
        self.assertEqual(self.m.booking.status, "used")

    def test_cannot_book_second_period_after_end(self):
        self.m.schedule(18 * 60, 60, self.now)
        self.m.refresh(local("2026-11-27", 18, 0))
        self.m.refresh(local("2026-11-27", 19, 0))
        with self.assertRaisesRegex(ValueError, "already-used"):
            self.m.schedule(20 * 60, 60, local("2026-11-27", 19, 5))

    def test_missed_booking_is_consumed(self):
        self.m.schedule(18 * 60, 60, self.now)
        self.assertEqual(self.m.refresh(local("2026-11-27", 19, 30)), "missed")
        with self.assertRaisesRegex(ValueError, "already-used"):
            self.m.schedule(20 * 60, 60, local("2026-11-27", 19, 31))

    def test_allowance_resets_at_local_midnight(self):
        self.m.schedule(18 * 60, 60, self.now)
        self.assertEqual(self.m.refresh(local("2026-11-28", 0, 1)), "day-reset")
        self.assertIsNone(self.m.booking)
        self.assertTrue(self.m.can_edit(local("2026-11-28", 9, 0)))

    def test_used_allowance_resets_at_local_midnight(self):
        self.m.schedule(18 * 60, 60, self.now)
        self.m.refresh(local("2026-11-27", 18, 0))
        self.m.refresh(local("2026-11-27", 19, 0))
        self.assertEqual(self.m.refresh(local("2026-11-28", 0, 0)), "day-reset")
        self.assertIsNone(self.m.booking)

    def test_all_supported_durations(self):
        for duration in ALLOWED:
            model = FreePeriodModel()
            self.assertFalse(model.schedule(18 * 60, duration, self.now))

    def test_unsupported_durations_are_rejected(self):
        for duration in (0, 30, 59, 61, 119, 121, 180):
            with self.subTest(duration=duration), self.assertRaises(ValueError):
                FreePeriodModel().schedule(18 * 60, duration, self.now)

    def test_past_start_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "past"):
            self.m.schedule(14 * 60, 60, self.now)

    def test_future_start_is_accepted(self):
        self.assertFalse(self.m.schedule(15 * 60 + 1, 60, self.now))

    def test_cross_midnight_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "cross-midnight"):
            self.m.schedule(23 * 60, 120, self.now)

    def test_ends_exactly_at_midnight_is_allowed(self):
        self.assertFalse(self.m.schedule(22 * 60, 120, local("2026-11-27", 20, 0)))

    def test_no_new_slot_at_or_after_2300(self):
        self.assertFalse(self.m.can_edit(local("2026-11-27", 23, 0)))
        self.assertFalse(self.m.can_edit(local("2026-11-27", 23, 1)))

    def test_last_minute_slot_before_2300_is_available(self):
        self.assertTrue(self.m.can_edit(local("2026-11-27", 22, 59)))

    def test_warning_is_suppressed_if_free_period_starts_before_break_deadline(self):
        self.m.schedule(18 * 60, 60, self.now)
        self.assertTrue(self.m.suppress_warning(self.now, 4 * 60 * 60))

    def test_warning_not_suppressed_if_break_is_due_before_free_period(self):
        self.m.schedule(18 * 60, 60, self.now)
        self.assertFalse(self.m.suppress_warning(self.now, 2 * 60 * 60))

    def test_active_period_has_remaining_time_but_used_period_does_not(self):
        self.m.schedule(18 * 60, 60, self.now)
        self.m.refresh(local("2026-11-27", 18, 0))
        self.assertIsNotNone(self.m.remaining(local("2026-11-27", 18, 10)))
        self.m.refresh(local("2026-11-27", 19, 0))
        self.assertIsNone(self.m.remaining(local("2026-11-27", 19, 1)))

    def test_json_round_trip_preserves_booking_record(self):
        self.m.schedule(19 * 60, 90, self.now)
        b = self.m.booking
        payload = json.dumps({"version": 1, "date": b.day.isoformat(), "start_minute": b.start_minute,
                              "duration_minutes": b.duration, "status": b.status})
        restored = json.loads(payload)
        self.assertEqual(restored["date"], "2026-11-27")
        self.assertEqual(restored["start_minute"], 1140)
        self.assertEqual(restored["duration_minutes"], 90)
        self.assertEqual(restored["status"], "scheduled")

class SourceContractTests(unittest.TestCase):
    def test_rust_entrypoint_declares_free_period_module(self):
        self.assertIn("mod free_period;", (ROOT / "src/main.rs").read_text())

    def test_scheduler_suppresses_enforcement_during_active_period(self):
        source=(ROOT/"src/scheduler.rs").read_text()
        self.assertIn("if self.daily_free_period.is_active() { return false; }", source)
        self.assertIn("will_start_before_deadline", source)

    def test_free_period_uses_json_and_application_data_path(self):
        source=(ROOT/"src/free_period.rs").read_text()
        self.assertIn("daily_free_period.json", source)
        self.assertIn("APPDATA", source)
        self.assertIn("fs::rename(&temporary, path)", source)

    def test_active_and_used_states_reject_edits(self):
        source=(ROOT/"src/free_period.rs").read_text()
        self.assertIn("FreePeriodStatus::Active =>", source)
        self.assertIn("FreePeriodStatus::Used", source)
        self.assertIn("can_edit_at", source)

    def test_ui_disables_time_and_duration_after_start(self):
        ui=(ROOT/"ui/pages/free-period.slint").read_text()
        self.assertIn("enabled: root.can-edit && !root.test-mode", ui)
        self.assertIn("root.active ? \"Free period is locked\"", ui)

    def test_ui_import_is_present_and_file_exists(self):
        app=(ROOT/"ui/app.slint").read_text()
        self.assertIn('import { FreePeriodPage } from "pages/free-period.slint";', app)
        self.assertTrue((ROOT/"ui/pages/free-period.slint").is_file())

    def test_app_does_not_show_warning_based_on_free_period_clock(self):
        source=(ROOT/"src/app.rs").read_text()
        self.assertIn("let break_remaining = scheduler.countdown_seconds();", source)
        self.assertIn("!free_period_precedes_break", source)

if __name__ == "__main__":
    unittest.main(verbosity=2)
