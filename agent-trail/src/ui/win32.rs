use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, EndPaint, FillRect, GetStockObject, SelectObject, SetBkMode, SetTextColor,
    TextOutW, BLACK_BRUSH, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, LoadCursorW, PostQuitMessage,
    RegisterClassW, ShowWindow, TranslateMessage, IDC_ARROW, MSG, WM_DESTROY, WM_PAINT, WNDCLASSW,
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
    let title = wide("AgentTrail — Agent Action Audit Trail");
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: h_instance,
        hIcon: std::ptr::null_mut(),
        hCursor: unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) },
        hbrBackground: unsafe { CreateSolidBrush(BG) },
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
    };
    unsafe { RegisterClassW(&wc) };
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            0x00CF_0000,
            100,
            100,
            1100,
            720,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            h_instance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        eprintln!("failed to create window");
        return 1;
    }
    unsafe {
        ShowWindow(hwnd, 1);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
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
    let mut ps = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rc);
    let panel = CreateSolidBrush(PANEL);
    let panel_rect = RECT { left: 0, top: 0, right: 300, bottom: rc.bottom };
    FillRect(hdc, &panel_rect, panel);
    SetBkMode(hdc, TRANSPARENT as i32);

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
    let mut y = 40i32;
    for (_session, ev) in events.iter().take(200) {
        let line = format!("[{:>4}] {} {:<9} {}", ev.seq, ev.timestamp, ev.kind.as_str(), ev.summary);
        let color = match ev.kind {
            crate::capture::events::ActionKind::Command => 0x008E_7CC0,
            crate::capture::events::ActionKind::File => 0x00F8_DB2F,
            crate::capture::events::ActionKind::Gui => 0x00D0_87D0,
            crate::capture::events::ActionKind::Checkpoint => 0x00F8_DB2F,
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

unsafe fn draw_text(hdc: windows_sys::Win32::Graphics::Gdi::HDC, x: i32, y: i32, text: &str) {
    let w = wide(text);
    TextOutW(hdc, x, y, w.as_ptr(), (w.len() - 1) as i32);
}
