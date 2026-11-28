//! Optional spoken advance warning using Windows' built-in speech synthesizer.
//! Questions and challenge narration have been removed from BreakGuard.

use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, OnceLock,
};
use std::thread;
use std::time::Duration;

static SPEECH_QUEUE: OnceLock<Result<mpsc::Sender<SpeechJob>, String>> = OnceLock::new();
static ACTIVE_GENERATION: AtomicU64 = AtomicU64::new(0);

struct SpeechJob {
    generation: u64,
    text: String,
}

fn speech_sender() -> Result<&'static mpsc::Sender<SpeechJob>, String> {
    match SPEECH_QUEUE.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<SpeechJob>();
        thread::Builder::new()
            .name("breakguard-warning-speech".into())
            .spawn(move || {
                for job in receiver {
                    if job.generation != ACTIVE_GENERATION.load(Ordering::Acquire) { continue; }
                    if let Err(error) = speak_blocking_generation(&job.text, Some(job.generation)) {
                        eprintln!("BreakGuard warning audio: {error}");
                    }
                }
            })
            .map(|_| sender)
            .map_err(|error| format!("Could not start the warning audio worker: {error}"))
    }) {
        Ok(sender) => Ok(sender),
        Err(error) => Err(error.clone()),
    }
}

/// Speak the single advance warning. This replaces any older warning.
pub fn speak_warning_async(minutes: u32) -> Result<(), String> {
    let generation = ACTIVE_GENERATION.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    speech_sender()?.send(SpeechJob { generation, text: warning_text(minutes) })
        .map_err(|_| "The BreakGuard warning audio worker has stopped.".to_string())
}

/// Spoken warning used by the short `--test` countdown.
pub fn speak_demo_warning_async() -> Result<(), String> {
    let generation = ACTIVE_GENERATION.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    speech_sender()?.send(SpeechJob {
        generation,
        text: "Your demonstration break begins in five seconds. Please save your work now.".into(),
    }).map_err(|_| "The BreakGuard warning audio worker has stopped.".to_string())
}

pub fn warning_text(minutes: u32) -> String {
    let amount = if minutes == 1 { "one minute".to_string() } else { format!("{minutes} minutes") };
    format!("Your BreakGuard break begins in {amount}. Please save your work now.")
}

/// Stop any current or queued speech, for example when the app exits.
pub fn stop_speech() {
    ACTIVE_GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// Used by `--test-warning` (and the legacy `--test-audio` alias).
pub fn speak_blocking(text: &str) -> Result<(), String> {
    speak_blocking_generation(text, None)
}

fn powershell_script(text: &str) -> String {
    let safe = text.replace('\r', " ").replace('\n', " ").replace('\'', "''");
    format!(
        "$ErrorActionPreference = 'Stop'; Add-Type -AssemblyName System.Speech; $speaker = New-Object System.Speech.Synthesis.SpeechSynthesizer; try {{ $speaker.Rate = 0; $speaker.Volume = 100; $speaker.Speak('{safe}'); }} finally {{ $speaker.Dispose(); }}"
    )
}

fn speak_blocking_generation(text: &str, generation: Option<u64>) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::{
            io::Read,
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };
        if generation.is_some_and(|id| id != ACTIVE_GENERATION.load(Ordering::Acquire)) { return Ok(()); }
        let mut child = Command::new("powershell.exe")
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command"])
            .arg(powershell_script(text))
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("Could not launch Windows speech synthesis: {error}"))?;
        loop {
            if generation.is_some_and(|id| id != ACTIVE_GENERATION.load(Ordering::Acquire)) {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(());
            }
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => {
                    let mut detail = String::new();
                    if let Some(mut stderr) = child.stderr.take() { let _ = stderr.read_to_string(&mut detail); }
                    return Err(if detail.trim().is_empty() {
                        format!("Windows speech synthesis exited with {status}.")
                    } else { detail.trim().to_string() });
                }
                Ok(None) => thread::sleep(Duration::from_millis(25)),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("Could not monitor Windows speech synthesis: {error}"));
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (text, generation);
        Err("Spoken advance warnings are currently supported on Windows only.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warning_text_says_break_begins_in_one_minute_and_save_work() {
        let text = warning_text(1);
        assert!(text.contains("one minute"));
        assert!(text.contains("save your work"));
    }

    #[test]
    fn warning_text_uses_plural_minutes_when_needed() {
        assert!(warning_text(5).contains("5 minutes"));
        assert!(!warning_text(5).contains("5 minute."));
    }

    #[test]
    fn powershell_text_escapes_single_quotes_and_line_breaks() {
        let script = powershell_script("It's time\n to save");
        assert!(script.contains("It''s time  to save"));
        assert!(!script.contains('\n'));
    }
}
