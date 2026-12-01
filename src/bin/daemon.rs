#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    {
        vlc_rpc::win::attach_console();
        if vlc_rpc::win::already_running("vlc-rpc") {
            eprintln!("vlc-rpc is already running");
            return;
        }
    }
    vlc_rpc::daemon::run();
}
