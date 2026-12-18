//! Films one window as if it were a display, even behind other windows.

use super::{
    video_service::CapturerInfo,
    window_view::{frame, frame_size},
};
use crate::privacy_mode::{get_privacy_mode_conn_id, INVALID_PRIVACY_MODE_CONN_ID};
use hbb_common::{bail, ResultType};
use scrap::{would_block_if_equal, Frame, PixelBuffer, TraitCapturer};
use std::{
    collections::BTreeMap,
    io::{Error, ErrorKind, Result},
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::Mutex,
    time::{Duration, Instant},
};
use winapi::{
    shared::{
        minwindef::FALSE,
        windef::{HBITMAP, HDC, HWND, RECT},
    },
    um::{wingdi::*, winuser::*},
};

/// Windows are numbered from here, far above any real display.
pub const FIRST_DISPLAY: usize = 1000;
const MAX_WINDOWS: usize = 8;
// Copying a window costs much more than copying the screen, and nobody is
// working in it.
const BACKGROUND_INTERVAL: Duration = Duration::from_millis(200);

// The window is unset until the tracker has accepted it.
static WINDOWS: Mutex<BTreeMap<usize, Option<u64>>> = Mutex::new(BTreeMap::new());

/// The display number of a window, free again once dropped.
pub struct Slot(usize);

impl Slot {
    pub fn new() -> Option<Self> {
        let mut windows = WINDOWS.lock().unwrap();
        let display =
            (FIRST_DISPLAY..FIRST_DISPLAY + MAX_WINDOWS).find(|d| !windows.contains_key(d))?;
        windows.insert(display, None);
        Some(Self(display))
    }

    pub fn display(&self) -> usize {
        self.0
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        WINDOWS.lock().unwrap().remove(&self.0);
    }
}

/// Lets `display` be filmed.
pub fn set_window(display: usize, id: u64) {
    if let Some(window) = WINDOWS.lock().unwrap().get_mut(&display) {
        *window = Some(id);
    }
}

fn get_window(display: usize) -> Option<u64> {
    WINDOWS.lock().unwrap().get(&display).copied().flatten()
}

pub(super) fn get_capturer(display: usize) -> ResultType<CapturerInfo> {
    let Some(id) = get_window(display) else {
        bail!("Window {display} is not ready");
    };
    let hwnd = id as usize as HWND;
    let Some(r) = frame(hwnd) else {
        bail!("Window {display} is gone");
    };
    let capturer = Capturer::new(hwnd, display)?;
    let privacy_mode_id = get_privacy_mode_conn_id().unwrap_or(INVALID_PRIVACY_MODE_CONN_ID);
    Ok(CapturerInfo {
        origin: (r.left, r.top),
        width: capturer.width as _,
        height: capturer.height as _,
        ndisplay: 1,
        current: display,
        privacy_mode_id,
        _capturer_privacy_mode_id: privacy_mode_id,
        capturer: Box::new(capturer),
    })
}

struct Capturer {
    hwnd: HWND,
    display: usize,
    width: i32,
    height: i32,
    outer: (i32, i32),
    screen_dc: HDC,
    dc: HDC,
    bmp: HBITMAP,
    bits: *const u8,
    data: Vec<u8>,
    last: Vec<u8>,
    last_shot: Option<Instant>,
}

impl Capturer {
    fn new(hwnd: HWND, display: usize) -> Result<Self> {
        unsafe {
            let (Some(r), Some(outer)) = (frame(hwnd), outer_rect(hwnd)) else {
                return Err(ErrorKind::NotFound.into());
            };
            if IsIconic(hwnd) != FALSE {
                return Err(Error::new(ErrorKind::Other, "the window is minimized"));
            }
            let (width, height) = frame_size(&r);
            let outer = (outer.right - outer.left, outer.bottom - outer.top);
            if width <= 0 || height <= 0 || outer.0 < width || outer.1 < height {
                return Err(Error::new(ErrorKind::Other, "unexpected window size"));
            }
            let mut c = Self {
                hwnd,
                display,
                width,
                height,
                outer,
                screen_dc: GetDC(null_mut()),
                dc: null_mut(),
                bmp: null_mut(),
                bits: null_mut(),
                data: Vec::new(),
                last: Vec::new(),
                last_shot: None,
            };
            c.dc = CreateCompatibleDC(c.screen_dc);
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as _;
            info.bmiHeader.biWidth = outer.0;
            // Negative: the first row is the top one.
            info.bmiHeader.biHeight = -outer.1;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut bits = null_mut();
            c.bmp = CreateDIBSection(c.dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            c.bits = bits as _;
            if c.dc.is_null() || c.bmp.is_null() || c.bits.is_null() {
                return Err(Error::last_os_error());
            }
            SelectObject(c.dc, c.bmp as _);
            Ok(c)
        }
    }

    unsafe fn shoot(&mut self) -> Result<()> {
        let hwnd = self.hwnd;
        // The number may have been given to another window since.
        if get_window(self.display) != Some(hwnd as usize as u64) {
            return Err(ErrorKind::NotFound.into());
        }
        if IsIconic(hwnd) != FALSE || IsHungAppWindow(hwnd) != FALSE {
            return Err(ErrorKind::WouldBlock.into());
        }
        let (Some(r), Some(outer)) = (frame(hwnd), outer_rect(hwnd)) else {
            return Err(ErrorKind::NotFound.into());
        };
        if frame_size(&r) != (self.width, self.height)
            || (outer.right - outer.left, outer.bottom - outer.top) != self.outer
        {
            return Err(Error::new(ErrorKind::Other, "the window was resized"));
        }
        let (x, y) = (r.left - outer.left, r.top - outer.top);
        if x < 0 || y < 0 || x + self.width > self.outer.0 || y + self.height > self.outer.1 {
            return Err(Error::new(ErrorKind::Other, "unexpected window frame"));
        }
        let active = GetAncestor(GetForegroundWindow(), GA_ROOTOWNER) == hwnd;
        let done = if active {
            // On top, so that the screen also shows its menus and dialogs, which
            // are windows of their own.
            BitBlt(
                self.dc,
                x,
                y,
                self.width,
                self.height,
                self.screen_dc,
                r.left,
                r.top,
                SRCCOPY | CAPTUREBLT,
            )
        } else {
            if self
                .last_shot
                .map_or(false, |t| t.elapsed() < BACKGROUND_INTERVAL)
            {
                return Err(ErrorKind::WouldBlock.into());
            }
            PrintWindow(hwnd, self.dc, PW_RENDERFULLCONTENT)
        };
        if done == FALSE {
            return Err(Error::last_os_error());
        }
        self.last_shot = Some(Instant::now());
        GdiFlush();
        let stride = self.outer.0 as usize * 4;
        let row = self.width as usize * 4;
        self.data.clear();
        self.data.reserve(row * self.height as usize);
        for line in y as usize..(y + self.height) as usize {
            let start = self.bits.add(line * stride + x as usize * 4);
            self.data
                .extend_from_slice(std::slice::from_raw_parts(start, row));
        }
        Ok(())
    }
}

impl Drop for Capturer {
    fn drop(&mut self) {
        unsafe {
            // The bitmap can only go once nothing uses it.
            DeleteDC(self.dc);
            DeleteObject(self.bmp as _);
            ReleaseDC(null_mut(), self.screen_dc);
        }
    }
}

impl TraitCapturer for Capturer {
    fn frame<'a>(&'a mut self, _timeout: Duration) -> Result<Frame<'a>> {
        unsafe { self.shoot()? };
        would_block_if_equal(&mut self.last, &self.data)?;
        Ok(Frame::PixelBuffer(PixelBuffer::with_BGRA(
            &self.data,
            self.width as _,
            self.height as _,
        )))
    }

    // Plain memory, as with GDI: rules out the encoders that need a texture.
    fn is_gdi(&self) -> bool {
        true
    }

    fn set_gdi(&mut self) -> bool {
        true
    }

    #[cfg(feature = "vram")]
    fn device(&self) -> scrap::AdapterDevice {
        scrap::AdapterDevice::default()
    }

    #[cfg(feature = "vram")]
    fn set_output_texture(&mut self, _texture: bool) {}
}

/// Including the invisible resize borders, as PrintWindow draws them.
unsafe fn outer_rect(hwnd: HWND) -> Option<RECT> {
    let mut r: RECT = zeroed();
    (GetWindowRect(hwnd, &mut r) != FALSE).then_some(r)
}
