use std::io;
use std::sync::mpsc::SyncSender;

#[derive(Debug, Clone)]
pub struct GuiEvent {
    pub event: String,
    pub target: String,
    pub text: Option<String>,
}

impl GuiEvent {
    pub fn redacted(&self) -> GuiEvent {
        // No raw key codes, titles, or field contents: title heuristics cannot
        // establish whether a focused browser/native control contains a secret.
        GuiEvent { event: self.event.clone(), target: "[window metadata omitted]".into(), text: None }
    }
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use std::sync::mpsc::sync_channel;
    use std::thread::JoinHandle;
    use std::sync::{Arc, atomic::{AtomicU64, Ordering}};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    thread_local! {
        static EVENT_TX: std::cell::RefCell<Option<(SyncSender<GuiEvent>, Arc<AtomicU64>)>> = const { std::cell::RefCell::new(None) };
    }

    fn emit(event: &str) {
        EVENT_TX.with(|cell| {
            if let Some((tx, dropped)) = cell.borrow().as_ref() {
                // Never block a low-level hook; overload drops metadata.
                if tx.try_send(GuiEvent { event: event.into(), target: String::new(), text: None }.redacted()).is_err() {
                    dropped.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
    }

    unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN) { emit("key"); }
        CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
    }

    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 {
            match wparam as u32 {
                WM_LBUTTONDOWN => emit("click"),
                WM_RBUTTONDOWN => emit("right_click"),
                _ => {}
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
    }

    unsafe extern "system" fn foreground_proc(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
        emit("focus");
    }

    struct NativeHooks { keyboard: HHOOK, mouse: HHOOK, focus: HWINEVENTHOOK }
    impl Drop for NativeHooks {
        fn drop(&mut self) {
            unsafe {
                if !self.keyboard.is_null() { UnhookWindowsHookEx(self.keyboard); }
                if !self.mouse.is_null() { UnhookWindowsHookEx(self.mouse); }
                if !self.focus.is_null() { UnhookWinEvent(self.focus); }
            }
            EVENT_TX.with(|cell| cell.borrow_mut().take());
        }
    }

    pub struct InputHooks { thread_id: u32, worker: Option<JoinHandle<io::Result<()>>>, dropped: Arc<AtomicU64> }
    impl InputHooks {
        pub fn stop(&mut self) -> io::Result<()> {
            if let Some(worker) = self.worker.take() {
                if !worker.is_finished() && unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                worker.join().map_err(|_| io::Error::other("input hook thread failed"))??;
                if self.dropped.load(Ordering::Relaxed) != 0 {
                    return Err(io::Error::other("input capture queue overflowed/disconnected; metadata was lost"));
                }
            }
            Ok(())
        }
    }
    impl Drop for InputHooks { fn drop(&mut self) { let _ = self.stop(); } }

    pub fn start_input_hooks(tx: SyncSender<GuiEvent>) -> io::Result<InputHooks> {
        let (ready_tx, ready_rx) = sync_channel(1);
        let dropped = Arc::new(AtomicU64::new(0));
        let dropped_worker = dropped.clone();
        let worker = std::thread::spawn(move || {
            EVENT_TX.with(|cell| *cell.borrow_mut() = Some((tx, dropped_worker)));
            unsafe {
                // Ensure the thread message queue exists before acknowledging startup.
                let mut msg: MSG = std::mem::zeroed();
                PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
                let module = GetModuleHandleW(std::ptr::null());
                let hooks = NativeHooks {
                    keyboard: SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), module, 0),
                    mouse: SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0),
                    focus: SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND,
                        std::ptr::null_mut(), Some(foreground_proc), 0, 0, WINEVENT_OUTOFCONTEXT),
                };
                if hooks.keyboard.is_null() || hooks.mouse.is_null() || hooks.focus.is_null() {
                    let _ = ready_tx.send(Err(io::Error::other("input hook installation failed")));
                    return Err(io::Error::other("input hook installation failed"));
                }
                if ready_tx.send(Ok(GetCurrentThreadId())).is_err() { return Ok(()); }
                loop {
                    match GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) {
                        -1 => return Err(io::Error::last_os_error()),
                        0 => break,
                        _ => { TranslateMessage(&msg); DispatchMessageW(&msg); }
                    }
                }
                drop(hooks);
            }
            Ok(())
        });
        match ready_rx.recv() {
            Ok(Ok(thread_id)) => Ok(InputHooks { thread_id, worker: Some(worker), dropped }),
            Ok(Err(e)) => { let _ = worker.join(); Err(e) }
            Err(_) => { let _ = worker.join(); Err(io::Error::other("input hook startup failed")) }
        }
    }
}

#[cfg(windows)]
pub use win32::{start_input_hooks, InputHooks};

#[cfg(not(windows))]
pub struct InputHooks;
#[cfg(not(windows))]
impl InputHooks { pub fn stop(&mut self) -> io::Result<()> { Ok(()) } }
#[cfg(not(windows))]
pub fn start_input_hooks(_tx: SyncSender<GuiEvent>) -> io::Result<InputHooks> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "GUI input hooks are only available on Windows"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_metadata_is_fail_closed_even_without_sensitive_title() {
        let ev = GuiEvent { event: "key".into(), target: "ordinary browser title".into(), text: Some("vk=0x0041".into()) };
        let r = ev.redacted();
        assert_eq!(r.text, None);
        assert!(!r.target.contains("browser"));
        assert_eq!(r.event, "key");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires interactive Windows desktop; run manually"]
    fn hooks_install_and_shutdown() {
        let (tx, _rx) = std::sync::mpsc::sync_channel(32);
        let mut hooks = start_input_hooks(tx).unwrap();
        hooks.stop().unwrap();
    }
}
