use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows_sys::Win32::System::Threading::CreateMutexW;

/// The binaries are GUI-subsystem so they start without a console window.
/// When launched from a terminal, borrow that terminal so log lines still show.
pub fn attach_console() {
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// True when another process already holds the named lock. The lock is held
/// until this process exits.
pub fn already_running(name: &str) -> bool {
    let wide: Vec<u16> = format!("Local\\{name}").encode_utf16().chain(Some(0)).collect();
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, wide.as_ptr());
        !handle.is_null() && GetLastError() == ERROR_ALREADY_EXISTS
    }
}
