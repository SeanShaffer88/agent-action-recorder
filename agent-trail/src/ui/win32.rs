use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, EndPaint, FillRect, GetStockObject, InvalidateRect, SelectObject, SetBkMode,
    SetTextColor, TextOutW, BLACK_BRUSH, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, LoadCursorW, MessageBoxW,
    PostQuitMessage, RegisterClassW, ShowWindow, TranslateMessage, IDC_ARROW, MB_ICONQUESTION, MB_YESNO, MSG,
    WM_COMMAND, WM_CREATE, WM_DESTROY, WM_LBUTTONDOWN, WM_PAINT, WNDCLASSW,
};

use crate::capture::events::ActionKind;
use crate::capture::recorder::default_session_dir;
use crate::snapshot::store::{create_checkpoint, load_manifest, rollback_to_checkpoint};
use crate::timeline::{load_all_sessions, timeline_events, Filter, SessionSummary};
use crate::util::unix_millis_now;

const BG: u32 = 0x0028_2828;
const PANEL: u32 = 0x003C_3836;
const DETAIL: u32 = 0x0032_302F;
const FG: u32 = 0x00B2_DBEB;
const ACCENT: u32 = 0x002F_DBF8;
const MUTED: u32 = 0x00A8_99A8;
const CRIMSON: u32 = 0x00B8_2331;

const ID_BTN_CHECKPOINT: usize = 1001;
const ID_BTN_ROLLBACK: usize = 1002;
const SESSION_X: i32 = 12;
const SESSION_W: i32 = 288;
const TIMELINE_X: i32 = 320;
const ROW_H: i32 = 18;
const TOP: i32 = 40;

struct UiState {
    sessions: Vec<SessionSummary>,
    events: Vec<(String, crate::capture::events::ActionEvent)>,
    selected_session: Option<usize>,
    selected_event: Option<usize>,
    status: String,
}

static STATE: Mutex<Option<UiState>> = Mutex::new(None);

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn load_state() {
    let dir = PathBuf::from(std::env::var("AGENTTRAIL_SESSION_DIR").unwrap_or_else(|_| default_session_dir().to_string_lossy().to_string()));
    let sessions = load_all_sessions(&dir);
    let events = timeline_events(&sessions, &Filter::default());
    let mut guard = STATE.lock().unwrap();
    *guard = Some(UiState {
        sessions,
        events,
        selected_session: None,
        selected_event: None,
        status: "Ready. Click a session or timeline row; use buttons to checkpoint / roll back.".to_string(),
    });
}

pub fn run_app() -> i32 {
    load_state();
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
        WM_CREATE => {
            let mkbtn = |label: &str, id: usize, x: i32| {
                let w = wide(label);
                let cls = wide("BUTTON");
                CreateWindowExW(
                    0,
                    cls.as_ptr(),
                    w.as_ptr(),
                    0x0000_0004,
                    x,
                    8,
                    130,
                    24,
                    hwnd,
                    id as _,
                    GetModuleHandleW(std::ptr::null()),
                    std::ptr::null(),
                )
            };
            mkbtn("New checkpoint", ID_BTN_CHECKPOINT, 320);
            mkbtn("Rollback…", ID_BTN_ROLLBACK, 460);
            0
        }
        WM_LBUTTONDOWN => {
            let pt = POINT { x: (lparam & 0xFFFF) as i32, y: (lparam >> 16) as i32 };
            handle_click(hwnd, pt.x, pt.y);
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as usize;
            match id {
                ID_BTN_CHECKPOINT => do_checkpoint(hwnd),
                ID_BTN_ROLLBACK => do_rollback(hwnd),
                _ => {}
            }
            0
        }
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

fn handle_click(hwnd: HWND, x: i32, y: i32) {
    let mut guard = STATE.lock().unwrap();
    let Some(state) = guard.as_mut() else { return };
    if x < SESSION_X + SESSION_W && y >= TOP {
        let idx = ((y - TOP) / 22) as usize;
        if idx < state.sessions.len() {
            state.selected_session = Some(idx);
            state.selected_event = None;
            state.status = format!("Selected session {}", state.sessions[idx].path.display());
        }
    } else if x >= TIMELINE_X && y >= TOP {
        let idx = ((y - TOP) / ROW_H) as usize;
        if idx < state.events.len() {
            state.selected_event = Some(idx);
            state.status = format!("Selected event: {}", state.events[idx].1.summary);
        }
    }
    drop(guard);
    unsafe { InvalidateRect(hwnd, std::ptr::null(), 1) };
}

fn selected_workspace(state: &UiState) -> Option<String> {
    state
        .selected_session
        .and_then(|i| state.sessions.get(i))
        .and_then(|s| s.header.as_ref())
        .and_then(|h| h.workspace.clone())
}

fn do_checkpoint(hwnd: HWND) {
    let status = {
        let guard = STATE.lock().unwrap();
        match guard.as_ref() {
            None => "No state".to_string(),
            Some(state) => match selected_workspace(state) {
                Some(ws) => {
                    let id = format!("snap-{}", unix_millis_now());
                    match create_checkpoint(&PathBuf::from(&ws), "gui-checkpoint", &id) {
                        Ok(m) => format!("Checkpoint {id} created ({} files)", m.files.len()),
                        Err(e) => format!("Checkpoint failed: {e}"),
                    }
                }
                None => "Select a session with a workspace first".to_string(),
            },
        }
    };
    set_status(hwnd, &status);
}

fn do_rollback(hwnd: HWND) {
    let (ws, snap_id) = {
        let guard = STATE.lock().unwrap();
        match guard.as_ref() {
            None => (None, None),
            Some(state) => {
                let session = state.selected_session.and_then(|i| state.sessions.get(i));
                let ws = session.and_then(|s| s.header.as_ref()).and_then(|h| h.workspace.clone());
                let snap = session.and_then(|s| {
                    s.events
                        .iter()
                        .rev()
                        .find(|e| e.kind == ActionKind::Checkpoint)
                        .and_then(|e| e.details.get("snapshot_id").and_then(|v| v.as_str()).map(|s| s.to_string()))
                });
                (ws, snap)
            }
        }
    };
    let Some(ws) = ws else {
        set_status(hwnd, "Select a session with a workspace first");
        return;
    };
    let Some(snap_id) = snap_id else {
        set_status(hwnd, "No checkpoint recorded in the selected session");
        return;
    };
    let prompt = wide(&format!("Restore {ws} to checkpoint {snap_id}?"));
    let title = wide("AgentTrail rollback");
    let answer = unsafe { MessageBoxW(hwnd, prompt.as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONQUESTION) };
    if answer != 6 {
        set_status(hwnd, "Rollback cancelled");
        return;
    }
    match load_manifest(&snap_id).and_then(|m| rollback_to_checkpoint(&PathBuf::from(&ws), &m)) {
        Ok(report) => set_status(hwnd, &format!("Rolled back: {} restored, {} deleted, {} errors", report.restored, report.deleted, report.errors.len())),
        Err(e) => set_status(hwnd, &format!("Rollback failed: {e}")),
    }
}

fn set_status(hwnd: HWND, status: &str) {
    let mut guard = STATE.lock().unwrap();
    if let Some(state) = guard.as_mut() {
        state.status = status.to_string();
    }
    drop(guard);
    unsafe { InvalidateRect(hwnd, std::ptr::null(), 1) };
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rc);
    let detail_h = 180i32;
    let panel = CreateSolidBrush(PANEL);
    FillRect(hdc, &RECT { left: 0, top: 0, right: 300, bottom: rc.bottom }, panel);
    let detail_brush = CreateSolidBrush(DETAIL);
    FillRect(hdc, &RECT { left: 0, top: rc.bottom - detail_h, right: rc.right, bottom: rc.bottom }, detail_brush);
    SetBkMode(hdc, TRANSPARENT as i32);

    let guard = STATE.lock().unwrap();
    let Some(state) = guard.as_ref() else {
        EndPaint(hwnd, &ps);
        return;
    };

    SetTextColor(hdc, ACCENT);
    draw_text(hdc, SESSION_X, 10, "AgentTrail — Sessions");
    SetTextColor(hdc, FG);
    let mut y = TOP;
    for (i, s) in state.sessions.iter().take(20).enumerate() {
        let label = s.header.as_ref().map(|h| format!("{} ({})", h.name, &h.session_id[..8.min(h.session_id.len())])).unwrap_or_else(|| "?".into());
        if state.selected_session == Some(i) {
            SetTextColor(hdc, CRIMSON);
        } else {
            SetTextColor(hdc, FG);
        }
        draw_text(hdc, SESSION_X, y, &label);
        y += 22;
    }

    SetTextColor(hdc, ACCENT);
    draw_text(hdc, TIMELINE_X, 10, "Timeline (click a row for details)");
    let mut y = TOP;
    for (i, (_session, ev)) in state.events.iter().take(200).enumerate() {
        let line = format!("[{:>4}] {} {:<9} {}", ev.seq, ev.timestamp, ev.kind.as_str(), truncate(&ev.summary, 70));
        let color = if state.selected_event == Some(i) {
            CRIMSON
        } else {
            match ev.kind {
                ActionKind::Command => 0x008E_7CC0,
                ActionKind::File => 0x00F8_DB2F,
                ActionKind::Gui => 0x00D0_87D0,
                ActionKind::Checkpoint => 0x00F8_DB2F,
                _ => MUTED,
            }
        };
        SetTextColor(hdc, color);
        draw_text(hdc, TIMELINE_X, y, &line);
        y += ROW_H;
        if y > rc.bottom - detail_h - 10 {
            break;
        }
    }

    SetTextColor(hdc, ACCENT);
    draw_text(hdc, 12, rc.bottom - detail_h + 8, "Selected event");
    SetTextColor(hdc, FG);
    if let Some(i) = state.selected_event {
        if let Some((_, ev)) = state.events.get(i) {
            draw_text(hdc, 12, rc.bottom - detail_h + 26, &format!("[{}] {} {} — {}", ev.seq, ev.timestamp, ev.kind.as_str(), ev.summary));
            let detail = match ev.kind {
                ActionKind::File => ev.details.get("diff").and_then(|v| v.as_str()).unwrap_or("(no diff)").to_string(),
                ActionKind::Command => format!(
                    "exit={:?} cwd={}\n{}",
                    ev.details.get("exit_code").and_then(|v| v.as_i64()),
                    ev.details.get("cwd").and_then(|v| v.as_str()).unwrap_or(""),
                    ev.details.get("stdout").and_then(|v| v.as_str()).unwrap_or("")
                ),
                _ => ev.details.to_string(),
            };
            let mut dy = rc.bottom - detail_h + 44;
            for line in detail.lines().take(6) {
                draw_text(hdc, 12, dy, &truncate(line, 130));
                dy += 16;
            }
        }
    } else {
        draw_text(hdc, 12, rc.bottom - detail_h + 26, "(none selected)");
    }

    SetTextColor(hdc, MUTED);
    draw_text(hdc, 600, rc.bottom - 20, &truncate(&state.status, 70));

    SelectObject(hdc, GetStockObject(BLACK_BRUSH));
    EndPaint(hwnd, &ps);
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max { s.to_string() } else { format!("{}…", &s[..max.saturating_sub(1)]) }
}

unsafe fn draw_text(hdc: windows_sys::Win32::Graphics::Gdi::HDC, x: i32, y: i32, text: &str) {
    let w = wide(text);
    TextOutW(hdc, x, y, w.as_ptr(), (w.len() - 1) as i32);
}
