#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod autostart;
mod config;
mod free_period;
mod platform;
mod scheduler;
mod stats;
mod voice;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--install") {
        show_result("BreakGuard autostart", autostart::install());
        return;
    }
    if args.iter().any(|arg| arg == "--uninstall") {
        show_result("BreakGuard autostart", autostart::uninstall());
        return;
    }
    if args.iter().any(|arg| arg == "--test-warning" || arg == "--test-audio") {
        let cfg = config::load();
        let sample = if cfg.warning_minutes == 0 {
            "This is a BreakGuard speech test. Your advance warning is currently turned off.".to_string()
        } else {
            voice::warning_text(cfg.warning_minutes)
        };
        show_result("BreakGuard warning audio test", voice::speak_blocking(&sample));
        return;
    }
    let test_mode = args.iter().any(|arg| arg == "--test");
    if let Err(error) = app::run(test_mode) {
        show_error(&error);
    }
}

fn show_result(title: &str, result: Result<(), String>) {
    match result {
        Ok(()) => show_message(title, "The operation completed successfully."),
        Err(error) => show_error(&error),
    }
}

#[cfg(windows)]
fn show_message(title: &str, text: &str) {
    use winapi::um::winuser::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
    let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION); }
}

#[cfg(not(windows))]
fn show_message(title: &str, text: &str) { println!("{title}: {text}"); }

#[cfg(windows)]
fn show_error(text: &str) {
    use winapi::um::winuser::{MessageBoxW, MB_ICONERROR, MB_OK};
    let title: Vec<u16> = "BreakGuard".encode_utf16().chain(std::iter::once(0)).collect();
    let text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR); }
}

#[cfg(not(windows))]
fn show_error(text: &str) { eprintln!("BreakGuard: {text}"); }
