use crate::util::redact_text;

#[derive(Debug, Clone)]
pub struct GuiEvent {
    pub event: String,
    pub target: String,
    pub text: Option<String>,
}

impl GuiEvent {
    pub fn redacted(&self) -> GuiEvent {
        GuiEvent {
            event: self.event.clone(),
            target: self.target.clone(),
            text: self.text.as_deref().map(redact_text),
        }
    }
}

pub fn is_sensitive_field(target: &str) -> bool {
    let t = target.to_lowercase();
    ["password", "passwd", "secret", "token", "credit", "card", "ssn", "pin"]
        .iter()
        .any(|k| t.contains(k))
}

#[cfg(windows)]
pub mod win32 {
    use super::*;
    use std::sync::mpsc::Sender;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextW, SetWindowsHookExW, WH_KEYBOARD_LL, WH_MOUSE_LL,
    };

    pub fn start_input_hooks(tx: Sender<GuiEvent>) -> std::io::Result<()> {
        std::thread::spawn(move || {
            unsafe {
                let _kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), std::ptr::null_mut(), 0);
                let _ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), std::ptr::null_mut(), 0);
                let mut hwnd: HWND = std::ptr::null_mut();
                let mut buf = [0u16; 256];
                loop {
                    let fg = GetForegroundWindow();
                    if fg != hwnd {
                        hwnd = fg;
                        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                        if len > 0 {
                            let title = String::from_utf16_lossy(&buf[..len as usize]);
                            let _ = tx.send(GuiEvent { event: "focus".into(), target: title, text: None }.redacted());
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            }
        });
        Ok(())
    }

    unsafe extern "system" fn keyboard_proc(_code: i32, _wparam: WPARAM, _lparam: LPARAM) -> LRESULT {
        0
    }

    unsafe extern "system" fn mouse_proc(_code: i32, _wparam: WPARAM, _lparam: LPARAM) -> LRESULT {
        0
    }
}

#[cfg(windows)]
pub use win32::start_input_hooks;

#[cfg(not(windows))]
pub fn start_input_hooks(_tx: std::sync::mpsc::Sender<GuiEvent>) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "GUI input hooks are only available on Windows",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitive_fields_detected() {
        assert!(is_sensitive_field("PasswordBox"));
        assert!(is_sensitive_field("input#card-number"));
        assert!(!is_sensitive_field("search box"));
    }

    #[test]
    fn gui_text_redacted() {
        let ev = GuiEvent { event: "type".into(), target: "input".into(), text: Some("sk-abcdefghijklmnop123456".into()) };
        let r = ev.redacted();
        assert_eq!(r.text.as_deref(), Some("[REDACTED]"));
    }
}
