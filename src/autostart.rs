#[cfg(windows)]
mod windows_impl {
    use std::mem;
    use winapi::um::winnt::{KEY_SET_VALUE, REG_SZ};
    use winapi::um::winreg::{RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY_CURRENT_USER};

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    fn wide(value: &str) -> Vec<u16> { value.encode_utf16().chain(std::iter::once(0)).collect() }

    pub fn install() -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let command = wide(&format!("\"{}\"", exe.to_string_lossy()));
        let subkey = wide(RUN_KEY);
        let name = wide("BreakGuard");
        unsafe {
            let mut key = mem::zeroed();
            let status = RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut key);
            if status != 0 { return Err(format!("Could not open the Run registry key (error {status}).")); }
            let bytes = (command.len() * mem::size_of::<u16>()) as u32;
            let status = RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, command.as_ptr() as *const u8, bytes);
            RegCloseKey(key);
            if status == 0 { Ok(()) } else { Err(format!("Could not register autostart (error {status}).")) }
        }
    }

    pub fn uninstall() -> Result<(), String> {
        let subkey = wide(RUN_KEY);
        let name = wide("BreakGuard");
        unsafe {
            let mut key = mem::zeroed();
            let status = RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut key);
            if status != 0 { return Err(format!("Could not open the Run registry key (error {status}).")); }
            let status = RegDeleteValueW(key, name.as_ptr());
            RegCloseKey(key);
            if status == 0 || status == 2 { Ok(()) } else { Err(format!("Could not remove autostart (error {status}).")) }
        }
    }
}

#[cfg(windows)]
pub use windows_impl::{install, uninstall};

#[cfg(not(windows))]
pub fn install() -> Result<(), String> { Err("Windows autostart is only available on Windows.".into()) }
#[cfg(not(windows))]
pub fn uninstall() -> Result<(), String> { Err("Windows autostart is only available on Windows.".into()) }
