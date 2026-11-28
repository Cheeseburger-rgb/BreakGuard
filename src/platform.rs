#[cfg(windows)]
pub struct SingleInstance {
    handle: *mut std::ffi::c_void,
}

#[cfg(windows)]
impl SingleInstance {
    pub fn acquire() -> Result<Self, String> {
        use winapi::um::{errhandlingapi::GetLastError, handleapi::CloseHandle, synchapi::CreateMutexW};
        let name: Vec<u16> = "Local\\BreakGuard_2_SingleInstance".encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let handle = CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr());
            if handle.is_null() { return Err("Windows could not create the single-instance guard.".into()); }
            if GetLastError() == 183 {
                CloseHandle(handle);
                return Err("BreakGuard is already running. Open it from the notification area.".into());
            }
            Ok(Self { handle: handle as *mut std::ffi::c_void })
        }
    }
}

#[cfg(windows)]
impl Drop for SingleInstance {
    fn drop(&mut self) {
        use winapi::um::handleapi::CloseHandle;
        unsafe { CloseHandle(self.handle as winapi::um::winnt::HANDLE); }
    }
}
