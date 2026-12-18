//! Lists, activates and tracks one top-level window for a controlling peer.

use super::{ConnInner, Subscriber};
use base::message_proto::{Message, Misc, WindowInfo, WindowList, WindowRect};
use hbb_common::log;
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::{
        mpsc::{channel, RecvTimeoutError, Sender},
        Arc,
    },
    time::Duration,
};
use winapi::{
    shared::{
        minwindef::{BOOL, DWORD, FALSE, LPARAM, LRESULT, TRUE},
        windef::{HWND, POINT, RECT},
    },
    um::{dwmapi::DwmGetWindowAttribute, processthreadsapi::GetCurrentThreadId, winuser::*},
};

const EXTENDED_FRAME_BOUNDS: DWORD = 9;
const CLOAKED: DWORD = 14;
const MAX_TITLE: usize = 256;
// Short, as the peer must know about the title bar before the button goes down.
const POLL: Duration = Duration::from_millis(50);
const HIT_TEST_TIMEOUT_MS: u32 = 50;
const LOG_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Default, PartialEq)]
struct State {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    minimized: bool,
    caption: bool,
    own_display: bool,
}

enum Command {
    Focus,
    Report,
    Resize(i32, i32),
}

/// Tracks the selected window until dropped.
pub struct WindowView(Sender<Command>);

impl WindowView {
    pub fn start(id: u64, mut conn: ConnInner) -> Self {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            crate::platform::try_change_desktop();
            // The id comes from the peer: only accept one we would list.
            if !list().iter().any(|w| w.id == id) {
                send_rect(&mut conn, id, None, "");
                return;
            }
            let hwnd = id as usize as HWND;
            let slot = if super::window_display::is_supported() {
                match super::window_display::acquire() {
                    Ok(slot) => Some(slot),
                    Err(e) => {
                        log::error!("Window view: no virtual display: {e}");
                        send_rect(&mut conn, id, None, "window-view-no-display");
                        return;
                    }
                }
            } else {
                None
            };
            let home = slot.as_ref().and_then(|slot| move_to(hwnd, slot));
            activate(hwnd);
            place(hwnd, None);
            // Alone on its display, it has nothing to stay above of.
            let set_top = slot.is_none() && !is_topmost(hwnd);
            if set_top {
                set_topmost(hwnd, true);
            }
            let mut last = None;
            loop {
                let state = state(hwnd, slot.is_some());
                if state.is_none() {
                    send_rect(&mut conn, id, None, "");
                    break;
                }
                if state != last {
                    send_rect(&mut conn, id, state, "");
                    last = state;
                }
                match rx.recv_timeout(POLL) {
                    Ok(Command::Focus) => activate(hwnd),
                    Ok(Command::Resize(width, height)) => place(hwnd, Some((width, height))),
                    Ok(Command::Report) => last = None,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            if set_top {
                set_topmost(hwnd, false);
            }
            if let Some(home) = home {
                unsafe {
                    SetWindowPlacement(hwnd, &home);
                }
            }
        });
        Self(tx)
    }

    // Sending fails once the window is gone, which the peer has been told.
    pub fn focus(&self) {
        self.0.send(Command::Focus).ok();
    }

    /// Has the position sent again. False once the window is no longer tracked.
    pub fn report(&self) -> bool {
        self.0.send(Command::Report).is_ok()
    }

    pub fn resize(&self, width: i32, height: i32) {
        self.0.send(Command::Resize(width, height)).ok();
    }
}

pub fn send_list(mut conn: ConnInner) {
    std::thread::spawn(move || {
        crate::platform::try_change_desktop();
        let mut misc = Misc::new();
        misc.set_window_list(WindowList {
            windows: list(),
            ..Default::default()
        });
        send(&mut conn, misc);
    });
}

fn send(conn: &mut ConnInner, misc: Misc) {
    let mut msg = Message::new();
    msg.set_misc(misc);
    conn.send(Arc::new(msg));
}

fn send_rect(conn: &mut ConnInner, id: u64, state: Option<State>, error: &str) {
    let gone = state.is_none();
    let state = state.unwrap_or_default();
    let mut misc = Misc::new();
    misc.set_window_rect(WindowRect {
        id,
        x: state.x,
        y: state.y,
        width: state.width,
        height: state.height,
        gone,
        minimized: state.minimized,
        caption: state.caption,
        own_display: state.own_display,
        error: error.to_owned(),
        ..Default::default()
    });
    send(conn, misc);
}

fn list() -> Vec<WindowInfo> {
    let mut windows: Vec<WindowInfo> = Vec::new();
    unsafe {
        EnumWindows(Some(collect), &mut windows as *mut _ as LPARAM);
    }
    windows
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let windows = &mut *(lparam as *mut Vec<WindowInfo>);
    let tool = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0;
    if IsWindowVisible(hwnd) == FALSE
        || tool
        || !GetWindow(hwnd, GW_OWNER).is_null()
        || is_cloaked(hwnd)
    {
        return TRUE;
    }
    let mut title = [0u16; MAX_TITLE + 1];
    let len = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as _);
    if len > 0 {
        windows.push(WindowInfo {
            id: hwnd as usize as u64,
            title: String::from_utf16_lossy(&title[..len as usize]),
            ..Default::default()
        });
    }
    TRUE
}

unsafe fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: DWORD = 0;
    DwmGetWindowAttribute(
        hwnd,
        CLOAKED,
        &mut cloaked as *mut _ as _,
        size_of::<DWORD>() as _,
    ) == 0
        && cloaked != 0
}

fn state(hwnd: HWND, own_display: bool) -> Option<State> {
    unsafe {
        if IsWindow(hwnd) == FALSE || IsWindowVisible(hwnd) == FALSE {
            return None;
        }
        if IsIconic(hwnd) != FALSE {
            return Some(State {
                minimized: true,
                own_display,
                ..Default::default()
            });
        }
        let r = frame(hwnd)?;
        Some(State {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
            minimized: false,
            caption: on_caption(hwnd),
            own_display,
        })
    }
}

/// Visible frame in physical pixels, without the invisible resize borders.
unsafe fn frame(hwnd: HWND) -> Option<RECT> {
    let mut r: RECT = zeroed();
    let hr = DwmGetWindowAttribute(
        hwnd,
        EXTENDED_FRAME_BOUNDS,
        &mut r as *mut _ as _,
        size_of::<RECT>() as _,
    );
    if hr != 0 && GetWindowRect(hwnd, &mut r) == FALSE {
        return None;
    }
    Some(r)
}

/// Whether dragging from the cursor position would move the window.
unsafe fn on_caption(hwnd: HWND) -> bool {
    let mut p: POINT = zeroed();
    if GetCursorPos(&mut p) == FALSE {
        return false;
    }
    let pos = ((p.y as u16 as u32) << 16 | p.x as u16 as u32) as i32 as LPARAM;
    let mut target = WindowFromPoint(p);
    while !target.is_null() && GetAncestor(target, GA_ROOT) == hwnd {
        let mut hit = 0;
        if SendMessageTimeoutW(
            target,
            WM_NCHITTEST,
            0,
            pos,
            SMTO_ABORTIFHUNG,
            HIT_TEST_TIMEOUT_MS,
            &mut hit,
        ) == 0
        {
            return false;
        }
        match hit as LRESULT {
            HTCAPTION => return true,
            // Custom title bars are often a child that defers to its parent.
            HTTRANSPARENT => target = GetAncestor(target, GA_PARENT),
            _ => return false,
        }
    }
    false
}

/// Returns where the window was, to put it back.
fn move_to(hwnd: HWND, slot: &super::window_display::Slot) -> Option<WINDOWPLACEMENT> {
    let work = slot.work_area()?;
    unsafe {
        let mut home: WINDOWPLACEMENT = zeroed();
        home.length = size_of::<WINDOWPLACEMENT>() as _;
        if GetWindowPlacement(hwnd, &mut home) == FALSE {
            return None;
        }
        // A maximized window would snap back to its own display.
        if IsZoomed(hwnd) != FALSE || IsIconic(hwnd) != FALSE {
            ShowWindow(hwnd, SW_RESTORE);
        }
        let r = frame(hwnd)?;
        if SetWindowPos(
            hwnd,
            null_mut(),
            work.left,
            work.top,
            (r.right - r.left).min(work.right - work.left),
            (r.bottom - r.top).min(work.bottom - work.top),
            SWP_NOZORDER | SWP_NOACTIVATE,
        ) == FALSE
        {
            log::error!("Window view: failed to move the window to its display");
        }
        Some(home)
    }
}

/// Resizes the window if asked to, and keeps it inside the work area, as only
/// what is on screen can be shown.
fn place(hwnd: HWND, size: Option<(i32, i32)>) {
    unsafe {
        if IsIconic(hwnd) != FALSE {
            return;
        }
        let Some(mut r) = frame(hwnd) else {
            return;
        };
        let same_size = match size {
            // The peer rounds its own size.
            Some((width, height)) => {
                (r.right - r.left).abs_diff(width) <= 2 && (r.bottom - r.top).abs_diff(height) <= 2
            }
            None => true,
        };
        if IsZoomed(hwnd) != FALSE {
            if same_size {
                return;
            }
            ShowWindow(hwnd, SW_RESTORE);
            match frame(hwnd) {
                Some(restored) => r = restored,
                None => return,
            }
        }
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as _;
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut outer: RECT = zeroed();
        if GetMonitorInfoW(monitor, &mut info) == FALSE || GetWindowRect(hwnd, &mut outer) == FALSE
        {
            return;
        }
        let work = info.rcWork;
        let (width, height) = match size {
            Some(size) if !same_size => size,
            _ => (r.right - r.left, r.bottom - r.top),
        };
        let width = width.max(1).min(work.right - work.left);
        let height = height.max(1).min(work.bottom - work.top);
        let x = r.left.min(work.right - width).max(work.left);
        let y = r.top.min(work.bottom - height).max(work.top);
        if (x, y, width, height) == (r.left, r.top, r.right - r.left, r.bottom - r.top) {
            return;
        }
        if SetWindowPos(
            hwnd,
            null_mut(),
            x - (r.left - outer.left),
            y - (r.top - outer.top),
            width + (r.left - outer.left) + (outer.right - r.right),
            height + (r.top - outer.top) + (outer.bottom - r.bottom),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        ) == FALSE
        {
            hbb_common::throttled_log!(
                LOG_INTERVAL,
                warn,
                "Window view: failed to resize the window"
            );
        }
    }
}

fn is_topmost(hwnd: HWND) -> bool {
    unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 }
}

fn set_topmost(hwnd: HWND, on: bool) {
    let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe {
        if SetWindowPos(
            hwnd,
            after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        ) == FALSE
            && on
        {
            log::warn!("Window view: failed to keep the window above the others");
        }
    }
}

fn activate(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd) != FALSE {
            ShowWindow(hwnd, SW_RESTORE);
        }
        // A modal dialog disables its owner, which could then not take the keyboard.
        let hwnd = GetLastActivePopup(hwnd);
        if GetForegroundWindow() == hwnd {
            return;
        }
        // Windows only lets the foreground thread hand over the foreground.
        let current = GetCurrentThreadId();
        let front = GetWindowThreadProcessId(GetForegroundWindow(), null_mut());
        let attached =
            front != 0 && front != current && AttachThreadInput(current, front, TRUE) != FALSE;
        BringWindowToTop(hwnd);
        if SetForegroundWindow(hwnd) == FALSE {
            hbb_common::throttled_log!(
                LOG_INTERVAL,
                warn,
                "Window view: Windows refused to bring the window to the front"
            );
        }
        if attached {
            AttachThreadInput(current, front, FALSE);
        }
    }
}
