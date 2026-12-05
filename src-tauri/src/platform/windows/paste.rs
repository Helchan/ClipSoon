//! Synthetic Ctrl+V injection (backend-spec §5.2).
//!
//! One `SendInput` call delivers all four events; a partial insertion means the
//! modifier may be stuck, so the keys are released again before returning an
//! error so the caller can fall back to "already copied".

use std::mem::size_of;

use windows_sys::Win32::Foundation::SetLastError;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    MAPVK_VK_TO_VSC, VK_CONTROL, VK_V,
};

use super::win32::{error_text, last_error};

/// Inject Ctrl↓ V↓ V↑ Ctrl↑.
///
/// * `Ok(true)` – all four events were inserted.
/// * `Ok(false)` – nothing was inserted (clean failure, no key is stuck).
/// * `Err` – a partial insertion happened; the modifiers were released again.
pub fn send_paste() -> Result<bool, String> {
    // SAFETY: clearing the last error is part of the SendInput contract.
    unsafe {
        SetLastError(0);
    }
    let events = paste_events();
    // SAFETY: the array holds four fully initialised INPUT structures and the
    // size matches the structure version this binary was compiled against.
    let sent = unsafe {
        SendInput(
            events.len() as u32,
            events.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    let sent = sent as usize;

    if sent == events.len() {
        return Ok(true);
    }
    if sent > 0 {
        release_keys();
        return Err(format!(
            "无法注入粘贴按键：仅提交 {sent}/{} 个事件（{}）",
            events.len(),
            error_text(last_error())
        ));
    }
    Ok(false)
}

fn paste_events() -> [INPUT; 4] {
    [
        keyboard_event(VK_CONTROL, false),
        keyboard_event(VK_V, false),
        keyboard_event(VK_V, true),
        keyboard_event(VK_CONTROL, true),
    ]
}

fn keyboard_event(virtual_key: u16, key_up: bool) -> INPUT {
    // SAFETY: MapVirtualKeyW is a pure translation call for the current layout.
    let scan_code = unsafe { MapVirtualKeyW(virtual_key as u32, MAPVK_VK_TO_VSC) } as u16;
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: virtual_key,
                wScan: scan_code,
                dwFlags: if key_up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Best effort release of V and Ctrl after a partial injection.
fn release_keys() {
    let events = [keyboard_event(VK_V, true), keyboard_event(VK_CONTROL, true)];
    // SAFETY: two valid INPUT structures; the result is intentionally ignored.
    unsafe {
        SendInput(
            events.len() as u32,
            events.as_ptr(),
            size_of::<INPUT>() as i32,
        );
    }
}
