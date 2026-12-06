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
        GetForegroundWindow, GetWindowTextW, KBDLLHOOKSTRUCT, MSLLHOOKSTRUCT, SetWindowsHookExW, WH_KEYBOARD_LL,
        WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_RBUTTONDOWN,
    };

    fn foreground_title() -> String {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return String::new();
            }
            let mut buf = [0u16; 256];
            let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if len > 0 {
                String::from_utf16_lossy(&buf[..len as usize])
            } else {
                String::new()
            }
        }
    }

    pub fn start_input_hooks(tx: Sender<GuiEvent>) -> std::io::Result<()> {
        std::thread::spawn(move || {
            EVENT_TX.with(|t| *t.borrow_mut() = Some(tx));
            unsafe {
                let _kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), std::ptr::null_mut(), 0);
                let _ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), std::ptr::null_mut(), 0);
                let mut hwnd: HWND = std::ptr::null_mut();
                loop {
                    let fg = GetForegroundWindow();
                    if fg != hwnd {
                        hwnd = fg;
                        let title = foreground_title();
                        if !title.is_empty() {
                            EVENT_TX.with(|t| {
                                if let Some(tx) = t.borrow().as_ref() {
                                    let _ = tx.send(GuiEvent { event: "focus".into(), target: title, text: None }.redacted());
                                }
                            });
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            }
        });
        Ok(())
    }

    unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == 0 && wparam as u32 == WM_KEYDOWN {
            let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
            let title = foreground_title();
            let text = if is_sensitive_field(&title) {
                Some("[REDACTED]".to_string())
            } else {
                Some(format!("vk=0x{:04X}", kb.vkCode))
            };
            let _ = EVENT_TX.with(|t| {
                if let Some(tx) = t.borrow().as_ref() {
                    let _ = tx.send(GuiEvent { event: "key".into(), target: title, text }.redacted());
                }
            });
        }
        0
    }

    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == 0 && (wparam as u32 == WM_LBUTTONDOWN || wparam as u32 == WM_RBUTTONDOWN) {
            let ms = &*(lparam as *const MSLLHOOKSTRUCT);
            let title = foreground_title();
            let event = if wparam as u32 == WM_RBUTTONDOWN { "right_click" } else { "click" };
            let text = Some(format!("({}, {})", ms.pt.x, ms.pt.y));
            let _ = EVENT_TX.with(|t| {
                if let Some(tx) = t.borrow().as_ref() {
                    let _ = tx.send(GuiEvent { event: event.into(), target: title, text }.redacted());
                }
            });
        }
        0
    }

    thread_local! {
        static EVENT_TX: std::cell::RefCell<Option<Sender<GuiEvent>>> = const { std::cell::RefCell::new(None) };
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
