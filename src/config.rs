use std::{fs, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnforcementMode {
    Always,
    Scheduled,
    Manual,
}

impl EnforcementMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Scheduled => "scheduled",
            Self::Manual => "manual",
        }
    }

    pub fn from_str(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "scheduled" | "scheduled-hours" => Self::Scheduled,
            "manual" | "manual-sessions" => Self::Manual,
            _ => Self::Always,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Always => "Always Active",
            Self::Scheduled => "Scheduled Hours",
            Self::Manual => "Manual Sessions",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub interval_minutes: u32,
    pub break_minutes: u32,
    /// Minutes before the next break to show/speak the save-work warning; 0 disables it.
    pub warning_minutes: u32,
    pub mode: EnforcementMode,
    pub start_minute: u32,
    pub end_minute: u32,
    pub accent: String,
    pub quiet_mode: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            interval_minutes: 25,
            break_minutes: 5,
            warning_minutes: 1,
            mode: EnforcementMode::Always,
            start_minute: 8 * 60,
            end_minute: 22 * 60,
            accent: "green".into(),
            quiet_mode: false,
        }
    }
}

impl AppConfig {
    /// Normalize values loaded from disk or received from the UI.
    pub fn sanitize(&mut self) {
        self.interval_minutes = (self.interval_minutes.clamp(10, 45) / 5) * 5;
        self.break_minutes = ((self.break_minutes.clamp(1, 15) + 4) / 5) * 5;
        // 0 disables the advance warning; 1–5 minutes are supported.
        self.warning_minutes = self.warning_minutes.min(5);
        self.start_minute = self.start_minute.min(23 * 60 + 59);
        self.end_minute = self.end_minute.min(23 * 60 + 59);
        if !["green", "blue", "violet"].contains(&self.accent.as_str()) {
            self.accent = "green".into();
        }
    }
}

pub fn config_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.join("breakguard.conf")))
        .unwrap_or_else(|| PathBuf::from("breakguard.conf"))
}

pub fn load() -> AppConfig {
    let Ok(contents) = fs::read_to_string(config_path()) else {
        return AppConfig::default();
    };
    parse_contents(&contents)
}

/// Parse configuration text separately from filesystem access so it can be
/// covered by deterministic unit tests without changing the user's config.
fn parse_contents(contents: &str) -> AppConfig {
    let mut cfg = AppConfig::default();
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = if let Some((k, v)) = line.split_once('=') {
            (k.trim(), v.trim())
        } else {
            let mut parts = line.split_whitespace();
            (parts.next().unwrap_or(""), parts.next().unwrap_or(""))
        };
        match key {
            "interval" => if let Ok(v) = value.parse() { cfg.interval_minutes = v; },
            "break_min" | "break" => if let Ok(v) = value.parse() { cfg.break_minutes = v; },
            "warning_minutes" | "reminder_minutes" => if let Ok(v) = value.parse() { cfg.warning_minutes = v; },
            // Legacy challenge keys are deliberately ignored: BreakGuard no longer has questions.
            "problems" | "challenge_category" | "digits" => {},
            "mode" => cfg.mode = EnforcementMode::from_str(value),
            "start_minute" => if let Ok(v) = value.parse() { cfg.start_minute = v; },
            "end_minute" => if let Ok(v) = value.parse() { cfg.end_minute = v; },
            "start_hour" => if let Ok(v) = value.parse::<u32>() { cfg.start_minute = v.min(23) * 60; },
            "end_hour" => if let Ok(v) = value.parse::<u32>() { cfg.end_minute = v.min(23) * 60; },
            "accent" => cfg.accent = value.to_string(),
            "quiet_mode" => cfg.quiet_mode = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
    cfg.sanitize();
    cfg
}

fn serialize(cfg: &AppConfig) -> String {
    let mut clean = cfg.clone();
    clean.sanitize();
    format!(
        "# BreakGuard 2.2.3 preferences\ninterval = {}\nbreak_min = {}\nwarning_minutes = {}\nmode = {}\nstart_minute = {}\nend_minute = {}\naccent = {}\nquiet_mode = {}\n",
        clean.interval_minutes, clean.break_minutes, clean.warning_minutes, clean.mode.as_str(), clean.start_minute, clean.end_minute,
        clean.accent, clean.quiet_mode
    )
}

pub fn save(cfg: &AppConfig) -> Result<(), String> {
    fs::write(config_path(), serialize(cfg)).map_err(|e| format!("Could not save settings: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_safe_and_predictable() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.interval_minutes, 25);
        assert_eq!(cfg.break_minutes, 5);
        assert_eq!(cfg.warning_minutes, 1);
        assert_eq!(cfg.mode, EnforcementMode::Always);
        assert_eq!(cfg.start_minute, 480);
        assert_eq!(cfg.end_minute, 1320);
        assert_eq!(cfg.accent, "green");
        assert!(!cfg.quiet_mode);
    }

    #[test]
    fn interval_is_clamped_and_snapped_down_to_five_minute_steps() {
        let mut cfg = AppConfig::default();
        cfg.interval_minutes = 1;
        cfg.sanitize();
        assert_eq!(cfg.interval_minutes, 10);

        cfg.interval_minutes = 44;
        cfg.sanitize();
        assert_eq!(cfg.interval_minutes, 40);

        cfg.interval_minutes = 99;
        cfg.sanitize();
        assert_eq!(cfg.interval_minutes, 45);
    }

    #[test]
    fn break_duration_is_clamped_and_snapped_up_to_five_minute_steps() {
        let mut cfg = AppConfig::default();
        cfg.break_minutes = 1;
        cfg.sanitize();
        assert_eq!(cfg.break_minutes, 5);

        cfg.break_minutes = 6;
        cfg.sanitize();
        assert_eq!(cfg.break_minutes, 10);

        cfg.break_minutes = 99;
        cfg.sanitize();
        assert_eq!(cfg.break_minutes, 15);
    }

    #[test]
    fn warning_minutes_allow_off_and_clamp_to_five() {
        let mut cfg = AppConfig::default();
        cfg.warning_minutes = 0;
        cfg.sanitize();
        assert_eq!(cfg.warning_minutes, 0);
        cfg.warning_minutes = 5;
        cfg.sanitize();
        assert_eq!(cfg.warning_minutes, 5);
        cfg.warning_minutes = 99;
        cfg.sanitize();
        assert_eq!(cfg.warning_minutes, 5);
    }

    #[test]
    fn scheduled_minutes_and_accent_are_sanitized() {
        let mut cfg = AppConfig::default();
        cfg.start_minute = u32::MAX;
        cfg.end_minute = 1440;
        cfg.accent = "ultraviolet".into();
        cfg.sanitize();
        assert_eq!(cfg.start_minute, 1439);
        assert_eq!(cfg.end_minute, 1439);
        assert_eq!(cfg.accent, "green");
    }

    #[test]
    fn enforcement_mode_accepts_canonical_names_and_aliases() {
        assert_eq!(EnforcementMode::from_str("always"), EnforcementMode::Always);
        assert_eq!(EnforcementMode::from_str(" SCHEDULED "), EnforcementMode::Scheduled);
        assert_eq!(EnforcementMode::from_str("scheduled-hours"), EnforcementMode::Scheduled);
        assert_eq!(EnforcementMode::from_str("manual-sessions"), EnforcementMode::Manual);
        assert_eq!(EnforcementMode::from_str("unknown"), EnforcementMode::Always);
    }

    #[test]
    fn parser_accepts_equals_and_legacy_whitespace_formats_while_ignoring_removed_question_keys() {
        let cfg = parse_contents(
            "# comments are ignored\ninterval = 35\nbreak_min 10\nproblems = 4\nmode = scheduled-hours\nstart_hour = 7\nend_hour = 19\naccent = blue\nquiet_mode = true\nwarning_minutes = 5\n",
        );
        assert_eq!(cfg.interval_minutes, 35);
        assert_eq!(cfg.break_minutes, 10);
        assert_eq!(cfg.mode, EnforcementMode::Scheduled);
        assert_eq!(cfg.start_minute, 420);
        assert_eq!(cfg.end_minute, 1140);
        assert_eq!(cfg.accent, "blue");
        assert!(cfg.quiet_mode);
        assert_eq!(cfg.warning_minutes, 5);
    }

    #[test]
    fn malformed_and_unknown_values_do_not_panic_or_overwrite_defaults() {
        let cfg = parse_contents("interval = not-a-number\nbreak_min = nope\nproblems = ?\nchallenge_category = Logic\nunknown_key = 100\n");
        assert_eq!(cfg.interval_minutes, AppConfig::default().interval_minutes);
        assert_eq!(cfg.break_minutes, AppConfig::default().break_minutes);
    }

    #[test]
    fn serialization_round_trips_user_settings() {
        let mut cfg = AppConfig::default();
        cfg.interval_minutes = 40;
        cfg.break_minutes = 10;
        cfg.mode = EnforcementMode::Manual;
        cfg.start_minute = 510;
        cfg.end_minute = 1110;
        cfg.accent = "violet".into();
        cfg.quiet_mode = true;
        cfg.warning_minutes = 3;

        let restored = parse_contents(&serialize(&cfg));
        assert_eq!(restored.interval_minutes, cfg.interval_minutes);
        assert_eq!(restored.break_minutes, cfg.break_minutes);
        assert_eq!(restored.mode, cfg.mode);
        assert_eq!(restored.start_minute, cfg.start_minute);
        assert_eq!(restored.end_minute, cfg.end_minute);
        assert_eq!(restored.accent, cfg.accent);
        assert_eq!(restored.quiet_mode, cfg.quiet_mode);
        assert_eq!(restored.warning_minutes, cfg.warning_minutes);
    }
}
