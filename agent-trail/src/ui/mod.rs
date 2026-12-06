#[cfg(windows)]
pub mod win32;

#[cfg(not(windows))]
pub fn launch() -> i32 {
    eprintln!("The AgentTrail desktop UI is Windows-only (Win32). Use the CLI on this platform.");
    2
}

#[cfg(windows)]
pub fn launch() -> i32 {
    win32::run_app()
}
