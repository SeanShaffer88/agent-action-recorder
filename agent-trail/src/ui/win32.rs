use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateSolidBrush, FillRect, GetStockObject, SetBkMode, SetTextColor, TextOutW, BLACK_BRUSH, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, LoadCursorW, PostQuitMessage,
    RegisterClassW, ShowWindow, TranslateMessage, IDC_ARROW, WM_DESTROY, WM_PAINT, WNDCLASSW,
};

use crate::capture::recorder::default_session_dir;
use crate::timeline::{load_all_sessions, timeline_events, Filter};

const BG: u32 = 0x0028_2828;
const PANEL: u32 = 0x003C_3836;
const FG: u32 = 0x00B2_DBEB;
const ACCENT: u32 = 0x002F_DBF8;
const MUTED: u32 = 0x00A8_99A8;

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn run_app() -> i32 {
    let h_instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let class_name = wide("AgentTrailWindow");
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(wnd_proc),
        hInstance: h_instance,
        lpszClassName: class_name.as_ptr(),
        hCursor: unsafe { LoadCursorW(0, IDC_ARROW) },
        hbrBackground: unsafe { CreateSolidBrush(BG) },
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            wide("AgentTrail — Agent Action Audit Trail"),
            0x00CF_0000,
            100,
            100,
            1100,
            720,
            0,
            0,
            h_instance,
            std::ptr::null(),
        )
    };
    if hwnd == 0 {
        eprintln!("failed to create window");
        return 1;
    }
    unsafe {
        ShowWindow(hwnd, 1);
    }
    let mut msg = Default::default();
    unsafe {
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    0
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        WM_PAINT => {
            paint(hwnd);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn paint(hwnd: HWND) {
    use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, SelectObject, PAINTSTRUCT};
    let mut ps: PAINTSTRUCT = Default::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = Default::default();
    windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc);
    let panel = CreateSolidBrush(PANEL);
    let panel_rect = RECT { left: 0, top: 0, right: 300, bottom: rc.bottom };
    FillRect(hdc, &panel_rect, panel);
    SetBkMode(hdc, TRANSPARENT);

    let dir = PathBuf::from(std::env::var("AGENTTRAIL_SESSION_DIR").unwrap_or_else(|_| default_session_dir().to_string_lossy().to_string()));
    let sessions = load_all_sessions(&dir);
    let events = timeline_events(&sessions, &Filter::default());

    SetTextColor(hdc, ACCENT);
    draw_text(hdc, 12, 10, "AgentTrail — Sessions");
    SetTextColor(hdc, FG);
    let mut y = 40i32;
    for s in sessions.iter().take(20) {
        let label = s.header.as_ref().map(|h| format!("{} ({})", h.name, h.session_id)).unwrap_or_else(|| "?".into());
        draw_text(hdc, 12, y, &label);
        y += 22;
    }

    SetTextColor(hdc, ACCENT);
    draw_text(hdc, 320, 10, "Timeline");
    SetTextColor(hdc, FG);
    let mut y = 40i32;
    for (_session, ev) in events.iter().take(200) {
        let line = format!("[{:>4}] {} {:<9} {}", ev.seq, ev.timestamp, ev.kind.as_str(), ev.summary);
        let color = match ev.kind {
            crate::capture::events::ActionKind::Command => 0x00C0_7C8E,
            crate::capture::events::ActionKind::File => 0x002F_DBF8,
            crate::capture::events::ActionKind::Gui => 0x00D0_87D0,
            crate::capture::events::ActionKind::Checkpoint => 0x002F_DBF8,
            _ => MUTED,
        };
        SetTextColor(hdc, color);
        draw_text(hdc, 320, y, &line);
        y += 18;
        if y > rc.bottom - 20 {
            break;
        }
    }
    SelectObject(hdc, GetStockObject(BLACK_BRUSH));
    EndPaint(hwnd, &ps);
}

unsafe fn draw_text(hdc: isize, x: i32, y: i32, text: &str) {
    let w = wide(text);
    TextOutW(hdc, x, y, w.as_ptr(), (w.len() - 1) as i32);
}
