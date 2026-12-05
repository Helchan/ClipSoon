//! Synthetic Cmd+V for "paste after selection" (spec §5.1).
//!
//! Uses `CGEventCreateKeyboardEvent` with the real ANSI `V` key code instead of
//! a Unicode string event, so target apps see a normal key chord.

use super::hotkey::KEYCODE_V;
use std::ffi::c_void;

/// `kCGEventFlagMaskCommand`.
const FLAG_MASK_COMMAND: u64 = 1 << 20;
/// `kCGHIDEventTap`: post at the HID level so the event goes to the front app.
const HID_EVENT_TAP: u32 = 0;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventCreateKeyboardEvent(
        source: *const c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: *const c_void);
}

/// Inject Cmd↓ V↓ V↑ (mirrors `pynput`'s `controller.pressed(Key.cmd)`).
///
/// Returns `Ok(true)` once both events were posted; the OS gives no feedback on
/// delivery, matching the reference implementation (§5.1).
pub fn send_paste() -> Result<bool, String> {
    let down = create_key_event(true)?;
    // SAFETY: `down` was just created and is released exactly once below.
    unsafe {
        CGEventSetFlags(down, FLAG_MASK_COMMAND);
        CGEventPost(HID_EVENT_TAP, down);
        CFRelease(down.cast());
    }

    let up = create_key_event(false)?;
    // SAFETY: `up` was just created and is released exactly once below.
    unsafe {
        CGEventSetFlags(up, FLAG_MASK_COMMAND);
        CGEventPost(HID_EVENT_TAP, up);
        CFRelease(up.cast());
    }
    Ok(true)
}

fn create_key_event(key_down: bool) -> Result<*mut c_void, String> {
    // SAFETY: a null source means "combined session state", as documented by
    // `CGEventCreateKeyboardEvent`; no ownership is transferred to us.
    let event = unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), KEYCODE_V, key_down) };
    if event.is_null() {
        return Err("无法创建粘贴按键事件".into());
    }
    Ok(event)
}
