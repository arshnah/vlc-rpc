#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
#[path = "gui/gtk.rs"]
mod imp;

#[cfg(windows)]
#[path = "gui/win.rs"]
mod imp;

#[cfg(not(windows))]
fn main() -> gtk4::glib::ExitCode {
    imp::main()
}

#[cfg(windows)]
fn main() -> eframe::Result {
    imp::main()
}
