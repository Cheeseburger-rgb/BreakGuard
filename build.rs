use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    slint_build::compile("ui/app.slint").expect("Slint UI compilation failed");
    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-changed=assets/breakguard.ico");
    println!("cargo:rerun-if-changed=assets/breakguard.rc");
    println!("cargo:rerun-if-changed=assets/breakguard-icon-preview.png");

    // Embed the Windows Explorer icon when a resource compiler is installed.
    let target = env::var("TARGET").unwrap_or_default();
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    if target.ends_with("-windows-gnu") {
        let object = out_dir.join("breakguard_icon.o");
        let candidates = [env::var("WINDRES").ok(), Some("windres".into()), Some("x86_64-w64-mingw32-windres".into())];
        let mut linked = false;
        for candidate in candidates.into_iter().flatten() {
            let status = Command::new(candidate)
                .arg("assets/breakguard.rc")
                .arg("--output-format=coff")
                .arg("--output")
                .arg(&object)
                .current_dir(&manifest_dir)
                .status();
            if matches!(status, Ok(s) if s.success()) {
                println!("cargo:rustc-link-arg={}", object.display());
                linked = true;
                break;
            }
        }
        if !linked { println!("cargo:warning=windres not found; the app window and tray still use the embedded Slint PNG icon, but Explorer may show the default executable icon."); }
    } else if target.ends_with("-windows-msvc") {
        let resource = out_dir.join("breakguard_icon.res");
        let status = Command::new("rc.exe")
            .arg("/nologo")
            .arg(format!("/fo{}", resource.display()))
            .arg("assets\\breakguard.rc")
            .current_dir(&manifest_dir)
            .status();
        if matches!(status, Ok(s) if s.success()) { println!("cargo:rustc-link-arg={}", resource.display()); }
        else { println!("cargo:warning=rc.exe not found; the app window and tray still use the embedded Slint PNG icon."); }
    }

    // Keep a fallback ICO beside the built executable for Windows shortcuts.
    if let Some(profile_dir) = out_dir.ancestors().nth(3) {
        let _ = fs::copy(manifest_dir.join("assets/breakguard.ico"), profile_dir.join("breakguard.ico"));
    }
}
