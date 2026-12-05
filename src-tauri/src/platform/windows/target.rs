//! Foreground target capture, restoration and validation for Windows.
//!
//! The snapshot stores the top level HWND plus the actual focus HWND (from
//! `GetGUIThreadInfo`) together with their thread / process ids, which lets the
//! send pipeline detect stale or recycled windows (backend-spec §4.3).

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetAncestor, GetForegroundWindow, IsIconic, IsWindow, SetForegroundWindow,
    ShowWindow, GA_ROOT, SW_RESTORE,
};

use super::win32::{
    gui_thread_info, hwnd_from_u64, hwnd_to_u64, own_pid, process_image_path, sleep_ms,
    window_thread_process_id,
};
use crate::model::file_name;
use crate::platform::TargetSnapshot;

/// Capture the current foreground window as a send target.
///
/// Returns `None` when there is no foreground window or when ClipSoon itself owns
/// it (showing the panel must never become the target).
pub fn capture_target() -> Option<TargetSnapshot> {
    // SAFETY: read-only foreground query.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return None;
    }
    let (thread_id, process_id) = window_thread_process_id(hwnd);
    if thread_id == 0 || process_id == 0 || process_id == own_pid() {
        return None;
    }

    let mut focus_window = std::ptr::null_mut();
    let mut focus_thread = 0u32;
    let mut focus_pid = 0u32;
    if let Some(info) = gui_thread_info(thread_id) {
        if !info.hwndFocus.is_null() {
            focus_window = info.hwndFocus;
            let (thread, process) = window_thread_process_id(focus_window);
            focus_thread = thread;
            focus_pid = process;
        }
    }

    let app_name = process_image_path(process_id)
        .map(|path| {
            let name = file_name(&path);
            if name.is_empty() {
                path
            } else {
                name
            }
        })
        .unwrap_or_default();

    Some(TargetSnapshot {
        pid: process_id,
        app_name,
        window: hwnd_to_u64(hwnd),
        thread: thread_id,
        focus_window: hwnd_to_u64(focus_window),
        focus_thread,
        focus_pid,
    })
}

/// Activate a captured target.
///
/// Only a genuinely minimised window is restored (`SW_RESTORE` would otherwise
/// un-maximise the user's window). The foreground window is re-checked before
/// reporting success.
pub fn activate_target(target: &TargetSnapshot) -> bool {
    let hwnd = hwnd_from_u64(target.window);
    if hwnd.is_null() {
        return false;
    }
    // SAFETY: `IsWindow` only inspects the handle value.
    if unsafe { IsWindow(hwnd) } == 0 {
        return false;
    }
    let (thread_id, process_id) = window_thread_process_id(hwnd);
    if thread_id == 0 || process_id != target.pid {
        // HWND was recycled or the snapshot is stale.
        return false;
    }

    // SAFETY: restoring only when iconic keeps normal / maximised state intact.
    if unsafe { IsIconic(hwnd) } != 0 {
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
        }
        // Give the restore animation a moment before raising the window.
        sleep_ms(10);
    }

    // SAFETY: bringing our own target to the top; the return values are advisory.
    unsafe {
        BringWindowToTop(hwnd);
        SetForegroundWindow(hwnd);
    }

    // The foreground switch may be asynchronous; poll for a short budget (~300 ms)
    // so a caller on the UI thread is never blocked for long.
    for _ in 0..20 {
        // SAFETY: read-only foreground query.
        if unsafe { GetForegroundWindow() } == hwnd {
            return true;
        }
        sleep_ms(15);
    }
    false
}

/// Validate that the snapshot still describes the foreground window.
///
/// A match on the root window, its thread, its process, the focus HWND or the
/// focus thread is enough; the foreground belonging to ClipSoon itself is always
/// accepted so the panel can paste into its own search field.
pub fn target_is_valid(target: &TargetSnapshot) -> bool {
    if target.is_empty() {
        return false;
    }
    // SAFETY: read-only foreground query.
    let foreground = unsafe { GetForegroundWindow() };
    if foreground.is_null() {
        return false;
    }
    let (thread_id, process_id) = window_thread_process_id(foreground);
    if process_id == own_pid() {
        return true;
    }
    if target.window != 0 && hwnd_to_u64(foreground) == target.window {
        return true;
    }
    // SAFETY: read-only ancestor query.
    let root = unsafe { GetAncestor(foreground, GA_ROOT) };
    if target.window != 0 && hwnd_to_u64(root) == target.window {
        return true;
    }
    if target.focus_window != 0 && hwnd_to_u64(foreground) == target.focus_window {
        return true;
    }
    if target.pid != 0 && process_id == target.pid {
        return true;
    }
    if target.thread != 0 && thread_id == target.thread {
        return true;
    }
    if target.focus_pid != 0 && process_id == target.focus_pid {
        return true;
    }
    if target.focus_thread != 0 && thread_id == target.focus_thread {
        return true;
    }
    false
}

/// Full executable path of the process owning `hwnd` (used by plain text compat).
pub fn window_executable_path(hwnd: HWND) -> Option<String> {
    if hwnd.is_null() {
        return None;
    }
    let (_, process_id) = window_thread_process_id(hwnd);
    if process_id == 0 {
        return None;
    }
    process_image_path(process_id)
}
