//! Launch at login (HKCU Run) and the Windows answers for accessibility.
//!
//! Windows does not need the macOS accessibility permission.

use std::path::Path;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ,
};

use super::win32::{error_text, to_wide};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "ClipSoon";

/// Windows always has the equivalent of the macOS accessibility grant.
pub fn accessibility_trusted() -> bool {
    true
}

/// Enable or disable the `HKCU\...\Run\ClipSoon` entry.
///
/// The data is the quoted full executable path (`REG_SZ`). Disabling deletes the
/// value and treats a missing key/value as success.
pub fn set_launch_at_login(enabled: bool, app_path: &Path) -> Result<(), String> {
    let path = app_path.to_string_lossy();
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("无法更新开机自启动：程序路径为空".into());
    }
    let command = format!("\"{trimmed}\"");

    let result = if enabled { enable(&command) } else { disable() };
    result.map_err(|code| format!("无法更新开机自启动：{}", error_text(code)))
}

fn enable(command: &str) -> Result<(), u32> {
    let key_path = to_wide(RUN_KEY);
    let value_name = to_wide(VALUE_NAME);
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: the key path is NUL terminated and `key` is a valid out pointer.
    let created = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, key_path.as_ptr(), &mut key) };
    if created != ERROR_SUCCESS {
        return Err(created);
    }
    let wide: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
    let mut data = Vec::with_capacity(wide.len() * 2);
    for unit in &wide {
        data.extend_from_slice(&unit.to_le_bytes());
    }
    // SAFETY: REG_SZ data is a NUL terminated UTF-16 buffer; the length is in bytes.
    let written = unsafe {
        RegSetValueExW(
            key,
            value_name.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr(),
            data.len() as u32,
        )
    };
    // SAFETY: the handle came from RegCreateKeyW.
    unsafe {
        RegCloseKey(key);
    }
    if written != ERROR_SUCCESS {
        return Err(written);
    }
    Ok(())
}

fn disable() -> Result<(), u32> {
    let key_path = to_wide(RUN_KEY);
    let value_name = to_wide(VALUE_NAME);
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: the key path is NUL terminated and `key` is a valid out pointer.
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            key_path.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut key,
        )
    };
    if opened == ERROR_FILE_NOT_FOUND {
        // No Run key at all: nothing to delete.
        return Ok(());
    }
    if opened != ERROR_SUCCESS {
        return Err(opened);
    }
    // SAFETY: the handle came from RegOpenKeyExW with KEY_SET_VALUE.
    let deleted = unsafe { RegDeleteValueW(key, value_name.as_ptr()) };
    // SAFETY: close the handle opened above.
    unsafe {
        RegCloseKey(key);
    }
    if deleted != ERROR_SUCCESS && deleted != ERROR_FILE_NOT_FOUND {
        return Err(deleted);
    }
    Ok(())
}
