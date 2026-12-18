//! Lends a virtual display to each isolated window.

use super::window_slots::Slots;
use crate::virtual_display_manager::{self, amyuni_idd};
use hbb_common::{bail, ResultType};
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::Mutex,
    time::{Duration, Instant},
};
use winapi::{
    shared::{
        minwindef::{BOOL, FALSE, LPARAM, TRUE},
        windef::{HDC, HMONITOR, LPRECT, RECT},
    },
    um::winuser::*,
};

const PLUG_IN_TIMEOUT: Duration = Duration::from_secs(8);

// Held while plugging in, so that two windows cannot claim the same new display.
static SLOTS: Mutex<Slots> = Mutex::new(Slots::new());

/// A virtual display, free again once dropped. It stays plugged in for the next
/// window, as the driver cannot unplug a given one; they all go with the session.
pub struct Slot(String);

impl Drop for Slot {
    fn drop(&mut self) {
        SLOTS.lock().unwrap().release(&self.0);
    }
}

impl Slot {
    pub fn work_area(&self) -> Option<RECT> {
        let mut search = (self.0.as_str(), None);
        unsafe {
            EnumDisplayMonitors(
                null_mut(),
                null_mut(),
                Some(find_monitor),
                &mut search as *mut _ as LPARAM,
            );
        }
        search.1
    }
}

unsafe extern "system" fn find_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: LPRECT,
    search: LPARAM,
) -> BOOL {
    let search = &mut *(search as *mut (&str, Option<RECT>));
    let mut info: MONITORINFOEXW = zeroed();
    info.cbSize = size_of::<MONITORINFOEXW>() as _;
    if GetMonitorInfoW(monitor, &mut info as *mut _ as _) == FALSE {
        return TRUE;
    }
    let name = String::from_utf16_lossy(&info.szDevice);
    if name.trim_end_matches('\0') != search.0 {
        return TRUE;
    }
    search.1 = Some(info.rcWork);
    FALSE
}

pub fn is_supported() -> bool {
    // The driver is out of reach without the service.
    crate::platform::windows::is_self_service_running()
        && crate::platform::is_installed()
        && virtual_display_manager::is_amyuni_idd()
        && virtual_display_manager::is_virtual_display_supported()
}

/// Blocks until the display is usable.
pub fn acquire() -> ResultType<Slot> {
    // Privacy mode owns the virtual displays while it is on.
    if crate::privacy_mode::is_in_privacy_mode() {
        bail!("privacy mode is on");
    }
    let mut slots = SLOTS.lock().unwrap();
    let before = amyuni_idd::device_names();
    if let Some(name) = slots.take_free(&before) {
        return Ok(Slot(name));
    }
    amyuni_idd::plug_in_monitor()?;
    let start = Instant::now();
    while start.elapsed() < PLUG_IN_TIMEOUT {
        std::thread::sleep(Duration::from_millis(100));
        if let Some(name) = slots.take_new(&before, &amyuni_idd::device_names()) {
            // Dropping the slot takes the lock.
            drop(slots);
            let slot = Slot(name);
            while slot.work_area().is_none() {
                if start.elapsed() > PLUG_IN_TIMEOUT {
                    bail!("the virtual display has no desktop area");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            return Ok(slot);
        }
    }
    bail!("the virtual display did not appear")
}
