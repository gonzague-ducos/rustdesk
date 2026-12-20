//! Taskbar button of a local window that shows a remote application.

use super::wide_string;
use hbb_common::{bail, ResultType};
use std::{
    mem::zeroed,
    ptr::null_mut,
};
use winapi::{
    shared::{
        windef::{HICON, HWND},
        wtypes::VT_LPWSTR,
    },
    um::{
        propidl::PROPVARIANT,
        propkey::PKEY_AppUserModel_ID,
        propsys::IPropertyStore,
        shellapi::SHGetPropertyStoreForWindow,
        winuser::{
            CreateIcon, DestroyIcon, IsWindow, SendMessageTimeoutW, ICON_BIG, ICON_SMALL,
            SMTO_ABORTIFHUNG, WM_SETICON,
        },
    },
    Interface,
};
use windows::Win32::System::Com;

const MAX_ICON_SIDE: usize = 256;
const SET_ICON_TIMEOUT_MS: u32 = 1000;
// The color of the GD Remote icon.
const BADGE_COLOR: [u8; 3] = [0x1F, 0x4E, 0x79];

/// Gives the window a taskbar button of its own, with `rgba` as its icon if
/// there is one.
pub fn set_taskbar_button(
    hwnd: usize,
    rgba: &[u8],
    width: usize,
    height: usize,
) -> ResultType<()> {
    let hwnd = check_window(hwnd)?;
    let id = format!("{}.App.{}", crate::get_app_name(), hwnd as usize);
    set_app_id(hwnd, Some(&id))?;
    if rgba.is_empty() {
        return Ok(());
    }
    let icon = create_icon(rgba, width, height)?;
    // Both slots share the icon, so it is freed once.
    set_icon(hwnd, ICON_SMALL, icon);
    let old = set_icon(hwnd, ICON_BIG, icon);
    destroy_icon(old);
    Ok(())
}

/// Back to the button and the icon of the application, as the window may serve
/// another session.
pub fn reset_taskbar_button(hwnd: usize) -> ResultType<()> {
    let hwnd = check_window(hwnd)?;
    set_icon(hwnd, ICON_SMALL, null_mut());
    destroy_icon(set_icon(hwnd, ICON_BIG, null_mut()));
    set_app_id(hwnd, None)
}

fn check_window(hwnd: usize) -> ResultType<HWND> {
    let hwnd = hwnd as HWND;
    if unsafe { IsWindow(hwnd) } == 0 {
        bail!("The window is gone");
    }
    Ok(hwnd)
}

fn set_app_id(hwnd: HWND, id: Option<&str>) -> ResultType<()> {
    unsafe {
        let com = Com::CoInitializeEx(None, Com::COINIT_MULTITHREADED).is_ok();
        let mut store: *mut IPropertyStore = null_mut();
        let mut hr = SHGetPropertyStoreForWindow(
            hwnd,
            &IPropertyStore::uuidof(),
            &mut store as *mut _ as _,
        );
        if hr >= 0 && !store.is_null() {
            // Zeroed is VT_EMPTY, which removes the property.
            let mut value: PROPVARIANT = zeroed();
            let mut id = id.map(wide_string);
            if let Some(id) = id.as_mut() {
                value.vt = VT_LPWSTR as _;
                *value.data.pwszVal_mut() = id.as_mut_ptr();
            }
            hr = (*store).SetValue(&PKEY_AppUserModel_ID, &value);
            if hr >= 0 {
                hr = (*store).Commit();
            }
            (*store).Release();
        }
        if com {
            Com::CoUninitialize();
        }
        if hr < 0 {
            bail!("Failed to set the taskbar identity: 0x{:08X}", hr as u32);
        }
    }
    Ok(())
}

fn create_icon(rgba: &[u8], width: usize, height: usize) -> ResultType<HICON> {
    if !(1..=MAX_ICON_SIDE).contains(&width)
        || !(1..=MAX_ICON_SIDE).contains(&height)
        || rgba.len() != width * height * 4
    {
        bail!("Invalid icon: {width}x{height}, {} bytes", rgba.len());
    }
    let mut bgra = rgba.to_vec();
    add_badge(&mut bgra, width, height);
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    // Unused as the colors have an alpha channel. Rows are 16-bit aligned.
    let mask = vec![0u8; (width + 15) / 16 * 2 * height];
    let icon = unsafe {
        CreateIcon(
            null_mut(),
            width as _,
            height as _,
            1,
            32,
            mask.as_ptr(),
            bgra.as_ptr(),
        )
    };
    if icon.is_null() {
        bail!(
            "Failed to create the icon: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(icon)
}

/// A dot in the bottom right corner, as for a shortcut: the application is
/// remote.
fn add_badge(rgba: &mut [u8], width: usize, height: usize) {
    let side = (width.min(height) as f32 * 0.4).max(5.0);
    let radius = side / 2.0;
    let ring = (side / 8.0).max(1.0);
    let (cx, cy) = (width as f32 - radius, height as f32 - radius);
    for y in 0..height {
        for x in 0..width {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            // Anti-aliased edges.
            let coverage = (radius - d + 0.5).clamp(0.0, 1.0);
            if coverage == 0.0 {
                continue;
            }
            let inner = (radius - ring - d + 0.5).clamp(0.0, 1.0);
            let pixel = &mut rgba[(y * width + x) * 4..][..4];
            for c in 0..3 {
                let badge = BADGE_COLOR[c] as f32 * inner + 255.0 * (1.0 - inner);
                pixel[c] = (badge * coverage + pixel[c] as f32 * (1.0 - coverage)) as u8;
            }
            pixel[3] = (255.0 * coverage + pixel[3] as f32 * (1.0 - coverage)) as u8;
        }
    }
}

/// Returns the previous icon.
fn set_icon(hwnd: HWND, slot: u32, icon: HICON) -> HICON {
    let mut old = 0;
    // The window belongs to another thread, which must not block this one.
    unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_SETICON,
            slot as _,
            icon as _,
            SMTO_ABORTIFHUNG,
            SET_ICON_TIMEOUT_MS,
            &mut old,
        );
    }
    old as _
}

fn destroy_icon(icon: HICON) {
    if !icon.is_null() {
        unsafe { DestroyIcon(icon) };
    }
}
