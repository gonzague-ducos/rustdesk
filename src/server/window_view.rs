//! Lists, activates and tracks one top-level window for a controlling peer.

use super::{ConnInner, Subscriber};
use base::message_proto::{Message, Misc, WindowInfo, WindowList, WindowRect};
use hbb_common::log;
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use winapi::{
    shared::{
        minwindef::{BOOL, DWORD, FALSE, LPARAM, TRUE},
        windef::{HWND, RECT},
    },
    um::{dwmapi::DwmGetWindowAttribute, processthreadsapi::GetCurrentThreadId, winuser::*},
};

const EXTENDED_FRAME_BOUNDS: DWORD = 9;
const CLOAKED: DWORD = 14;
const MAX_TITLE: usize = 256;
const POLL: Duration = Duration::from_millis(200);

/// Tracks the selected window until dropped.
pub struct WindowView(Arc<AtomicBool>);

impl Drop for WindowView {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl WindowView {
    pub fn start(id: u64, mut conn: ConnInner) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::spawn(move || {
            crate::platform::try_change_desktop();
            // The id comes from the peer: only accept one we would list.
            if !list().iter().any(|w| w.id == id) {
                send_rect(&mut conn, id, None);
                return;
            }
            let hwnd = id as usize as HWND;
            activate(hwnd);
            let mut last = None;
            while !stopped.load(Ordering::Relaxed) {
                let bounds = bounds(hwnd);
                if bounds.is_none() {
                    send_rect(&mut conn, id, None);
                    return;
                }
                if bounds != last {
                    send_rect(&mut conn, id, bounds);
                    last = bounds;
                }
                std::thread::sleep(POLL);
            }
        });
        Self(stop)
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

fn send_rect(conn: &mut ConnInner, id: u64, bounds: Option<(i32, i32, i32, i32)>) {
    let (x, y, width, height) = bounds.unwrap_or_default();
    let mut misc = Misc::new();
    misc.set_window_rect(WindowRect {
        id,
        x,
        y,
        width,
        height,
        gone: bounds.is_none(),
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

/// Visible frame in physical pixels, without the invisible resize borders.
fn bounds(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        if IsWindow(hwnd) == FALSE || IsWindowVisible(hwnd) == FALSE || IsIconic(hwnd) != FALSE {
            return None;
        }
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
        Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
    }
}

fn activate(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd) != FALSE {
            ShowWindow(hwnd, SW_RESTORE);
        }
        // Windows only lets the foreground thread hand over the foreground.
        let current = GetCurrentThreadId();
        let front = GetWindowThreadProcessId(GetForegroundWindow(), null_mut());
        let attached =
            front != 0 && front != current && AttachThreadInput(current, front, TRUE) != FALSE;
        BringWindowToTop(hwnd);
        if SetForegroundWindow(hwnd) == FALSE {
            log::warn!("Window view: Windows refused to bring the window to the front");
        }
        if attached {
            AttachThreadInput(current, front, FALSE);
        }
    }
}
