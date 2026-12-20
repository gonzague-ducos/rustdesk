//! Lists, activates and tracks top-level windows for a controlling peer.

use super::{
    window_capture::{self, Slot},
    ConnInner, Subscriber,
};
use base::message_proto::{
    CursorData, Message, Misc, WindowInfo, WindowList, WindowLook, WindowRect,
};
use hbb_common::{bail, throttled_log, tokio::sync::oneshot, ResultType};
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::{
        mpsc::{channel, RecvTimeoutError, Sender},
        Arc,
    },
    time::{Duration, Instant},
};
use winapi::{
    shared::{
        minwindef::{BOOL, DWORD, FALSE, LPARAM, LRESULT, TRUE},
        windef::{HICON, HWND, POINT, RECT},
    },
    um::{dwmapi::DwmGetWindowAttribute, processthreadsapi::GetCurrentThreadId, winuser::*},
};

const EXTENDED_FRAME_BOUNDS: DWORD = 9;
const CLOAKED: DWORD = 14;
const MAX_TITLE: usize = 256;
// Short, as the peer must know about the title bar before the button goes down.
const POLL: Duration = Duration::from_millis(50);
const HIT_TEST_TIMEOUT_MS: u32 = 50;
const LOOK_INTERVAL: Duration = Duration::from_secs(1);
const GET_ICON_TIMEOUT_MS: u32 = 50;
const MAX_ICON_SIDE: i32 = 64;
const LOG_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Default, PartialEq)]
struct State {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    minimized: bool,
    caption: bool,
}

#[derive(PartialEq)]
struct Look {
    title: String,
    icon: HICON,
}

enum Command {
    Focus(oneshot::Sender<()>),
    Report,
    Resize(i32, i32),
}

/// Tracks and films the selected window until dropped.
pub struct WindowView {
    tx: Sender<Command>,
    slot: Slot,
}

impl WindowView {
    /// None if too many windows are open.
    pub fn start(id: u64, mut conn: ConnInner) -> Option<Self> {
        let slot = Slot::new()?;
        let display = slot.display();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            crate::platform::try_change_desktop();
            // The id comes from the peer: only accept one we would list.
            if !list().iter().any(|w| w.id == id) {
                send_rect(&mut conn, id, display, None, "");
                return;
            }
            let hwnd = id as usize as HWND;
            activate(hwnd);
            place(hwnd, None);
            window_capture::set_window(display, id);
            let mut last = None;
            let mut last_look: Option<(Look, Instant)> = None;
            loop {
                let state = state(hwnd);
                if state.is_none() {
                    send_rect(&mut conn, id, display, None, "");
                    return;
                }
                if state != last {
                    send_rect(&mut conn, id, display, state, "");
                    last = state;
                }
                if last_look
                    .as_ref()
                    .map_or(true, |(_, at)| at.elapsed() >= LOOK_INTERVAL)
                {
                    let look = Look {
                        title: title(hwnd),
                        icon: icon(hwnd),
                    };
                    if last_look.as_ref().map(|(look, _)| look) != Some(&look) {
                        send_look(&mut conn, id, &look);
                    }
                    last_look = Some((look, Instant::now()));
                }
                match rx.recv_timeout(POLL) {
                    Ok(Command::Focus(done)) => {
                        activate(hwnd);
                        // The peer may have stopped waiting.
                        done.send(()).ok();
                    }
                    Ok(Command::Resize(width, height)) => place(hwnd, Some((width, height))),
                    Ok(Command::Report) => {
                        last = None;
                        last_look = None;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Some(Self { tx, slot })
    }

    pub fn display(&self) -> usize {
        self.slot.display()
    }

    // Sending fails once the window is gone, which the peer has been told.

    /// Resolves once the window is in front, or cannot be.
    pub fn focus(&self) -> oneshot::Receiver<()> {
        let (tx, rx) = oneshot::channel();
        self.tx.send(Command::Focus(tx)).ok();
        rx
    }

    /// Has the position sent again. False once the window is no longer tracked.
    pub fn report(&self) -> bool {
        self.tx.send(Command::Report).is_ok()
    }

    pub fn resize(&self, width: i32, height: i32) {
        self.tx.send(Command::Resize(width, height)).ok();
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

pub fn send_too_many(mut conn: ConnInner, id: u64) {
    send_rect(&mut conn, id, 0, None, "window-view-too-many");
}

fn send_rect(
    conn: &mut ConnInner,
    id: u64,
    display: usize,
    state: Option<State>,
    error: &str,
) {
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
        display: display as _,
        error: error.to_owned(),
        ..Default::default()
    });
    send(conn, misc);
}

fn send_look(conn: &mut ConnInner, id: u64, look: &Look) {
    let icon: CursorData = if look.icon.is_null() {
        Default::default()
    } else {
        icon_data(look.icon).unwrap_or_else(|e| {
            throttled_log!(LOG_INTERVAL, warn, "Window view: failed to read an icon: {e}");
            Default::default()
        })
    };
    let mut misc = Misc::new();
    misc.set_window_look(WindowLook {
        id,
        title: look.title.clone(),
        icon: icon.colors,
        icon_width: icon.width,
        icon_height: icon.height,
        ..Default::default()
    });
    send(conn, misc);
}

fn title(hwnd: HWND) -> String {
    let mut title = [0u16; MAX_TITLE + 1];
    let len = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as _) };
    String::from_utf16_lossy(&title[..len.max(0) as usize])
}

/// Null if the window has none. It belongs to the window.
fn icon(hwnd: HWND) -> HICON {
    unsafe {
        for kind in [ICON_BIG, ICON_SMALL2] {
            let mut icon = 0;
            if SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                kind as _,
                0,
                SMTO_ABORTIFHUNG,
                GET_ICON_TIMEOUT_MS,
                &mut icon,
            ) != 0
                && icon != 0
            {
                return icon as _;
            }
        }
        GetClassLongPtrW(hwnd, GCLP_HICON) as _
    }
}

fn icon_data(icon: HICON) -> ResultType<CursorData> {
    // Icons and cursors are the same objects.
    let data = crate::platform::windows::get_cursor_data(icon as _)?;
    if data.width <= MAX_ICON_SIDE && data.height <= MAX_ICON_SIDE {
        return Ok(data);
    }
    unsafe {
        let small = CopyImage(icon as _, IMAGE_ICON, MAX_ICON_SIDE, MAX_ICON_SIDE, 0) as HICON;
        if small.is_null() {
            bail!("CopyImage: {}", std::io::Error::last_os_error());
        }
        let data = crate::platform::windows::get_cursor_data(small as _);
        DestroyIcon(small);
        data
    }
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
    if !is_shown(hwnd) || !GetWindow(hwnd, GW_OWNER).is_null() {
        return TRUE;
    }
    let title = title(hwnd);
    if !title.is_empty() {
        windows.push(WindowInfo {
            id: hwnd as usize as u64,
            title,
            ..Default::default()
        });
    }
    TRUE
}

/// Visible on screen, not counting tool windows such as floating palettes.
unsafe fn is_shown(hwnd: HWND) -> bool {
    IsWindowVisible(hwnd) != FALSE
        && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0
        && !is_cloaked(hwnd)
}

fn process_of(hwnd: HWND) -> DWORD {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

/// The first shown window of `pid` from the top that `accept` takes.
unsafe fn top_of_process(pid: DWORD, accept: impl Fn(HWND) -> bool) -> Option<HWND> {
    let mut w = GetTopWindow(null_mut());
    while !w.is_null() {
        if process_of(w) == pid && is_shown(w) && accept(w) {
            return Some(w);
        }
        w = GetWindow(w, GW_HWNDNEXT);
    }
    None
}

/// Whether the window, or a window shown for it, has the keyboard.
///
/// Office owns its dialogs with a hidden window rather than with the document
/// window, so a window of the same program also counts, if no other window of
/// that program that could be listed is above this one.
pub fn is_in_front(hwnd: HWND) -> bool {
    unsafe {
        let front = GetForegroundWindow();
        if front.is_null() {
            return false;
        }
        if GetAncestor(front, GA_ROOTOWNER) == hwnd {
            return true;
        }
        let pid = process_of(hwnd);
        process_of(front) == pid
            && top_of_process(pid, |w| GetWindow(w, GW_OWNER).is_null()) == Some(hwnd)
    }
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

fn state(hwnd: HWND) -> Option<State> {
    unsafe {
        if IsWindow(hwnd) == FALSE || IsWindowVisible(hwnd) == FALSE {
            return None;
        }
        if IsIconic(hwnd) != FALSE {
            return Some(State {
                minimized: true,
                ..Default::default()
            });
        }
        let r = frame(hwnd)?;
        let (width, height) = frame_size(&r);
        Some(State {
            x: r.left,
            y: r.top,
            width,
            height,
            minimized: false,
            caption: on_caption(hwnd, &r),
        })
    }
}

/// Visible frame in physical pixels, without the invisible resize borders.
pub fn frame(hwnd: HWND) -> Option<RECT> {
    unsafe {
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
}

/// What is shown of the frame: video encoders want even sizes.
pub fn frame_size(r: &RECT) -> (i32, i32) {
    ((r.right - r.left) & !1, (r.bottom - r.top) & !1)
}

/// Whether dragging from the cursor position would move the window.
unsafe fn on_caption(hwnd: HWND, r: &RECT) -> bool {
    let mut p: POINT = zeroed();
    if GetCursorPos(&mut p) == FALSE
        || p.x < r.left
        || p.x >= r.right
        || p.y < r.top
        || p.y >= r.bottom
    {
        return false;
    }
    let pos = ((p.y as u16 as u32) << 16 | p.x as u16 as u32) as i32 as LPARAM;
    let mut target = WindowFromPoint(p);
    if GetAncestor(target, GA_ROOT) != hwnd {
        // Behind another window, or under one of its own menus.
        if is_in_front(hwnd) {
            return false;
        }
        target = hwnd;
    }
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
            throttled_log!(
                LOG_INTERVAL,
                warn,
                "Window view: failed to resize the window"
            );
        }
    }
}

fn activate(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd) != FALSE {
            ShowWindow(hwnd, SW_RESTORE);
        }
        // A modal dialog disables its owner, which could then not take the
        // keyboard, and must stay above it.
        let hwnd = if IsWindowEnabled(hwnd) == FALSE {
            top_of_process(process_of(hwnd), |w| {
                w != hwnd && IsWindowEnabled(w) != FALSE
            })
            .unwrap_or_else(|| GetLastActivePopup(hwnd))
        } else {
            GetLastActivePopup(hwnd)
        };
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
            throttled_log!(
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
