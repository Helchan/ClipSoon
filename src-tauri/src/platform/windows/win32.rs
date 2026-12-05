//! Thin, explicitly `unsafe` Win32 helpers shared by the Windows platform modules.
//!
//! Everything here is a low level building block: wide string bridges, the
//! clipboard open/close lock, global memory ownership, the message-only window
//! used by the clipboard + hotkey hosts, and small process/window queries.
//!
//! Ownership rules used by all callers:
//! * `ClipboardLock` closes the clipboard in `Drop` when it was not closed
//!   explicitly, so every `OpenClipboard` is paired with a `CloseClipboard`.
//! * `alloc_global` returns memory owned by the caller. After a successful
//!   `SetClipboardData` the *system* owns the handle and it must not be freed.

use std::sync::OnceLock;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, GlobalFree, ERROR_CLASS_ALREADY_EXISTS, HANDLE, HGLOBAL, HWND,
    LPARAM, LRESULT, WIN32_ERROR, WPARAM,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardFormatNameW,
    GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    FormatMessageW, FORMAT_MESSAGE_FROM_SYSTEM, FORMAT_MESSAGE_IGNORE_INSERTS,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GHND};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetGUIThreadInfo, GetMessageW,
    GetWindowThreadProcessId, RegisterClassW, UnregisterClassW, GUITHREADINFO, HWND_MESSAGE, MSG,
    WNDCLASSW,
};

use super::pure::{CSV_FORMAT_NAME, HTML_FORMAT_NAME, INTERNAL_WRITE_FORMAT};

/// Format used to store the `DROPEFFECT_COPY` value of a file payload.
pub const PREFERRED_DROP_EFFECT_FORMAT: &str = "Preferred DropEffect";

/// UTF-8 → NUL terminated UTF-16.
pub fn to_wide(text: &str) -> Vec<u16> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    wide
}

/// UTF-16 (without terminator) → `String`.
pub fn from_wide(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

/// Current Win32 error code (0 when the last call succeeded).
pub fn last_error() -> u32 {
    unsafe { GetLastError() }
}

/// Human readable error text, always Chinese for the user facing prefix.
pub fn error_text(code: WIN32_ERROR) -> String {
    if code == 0 {
        return "未知错误".to_string();
    }
    let mut buffer = [0u16; 512];
    let length = unsafe {
        FormatMessageW(
            FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS,
            std::ptr::null(),
            code,
            0,
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            std::ptr::null(),
        )
    };
    if length == 0 {
        return format!("错误码 {code}（0x{code:08X}）");
    }
    let message = String::from_utf16_lossy(&buffer[..length as usize]);
    let trimmed = message
        .trim_end_matches(|character: char| {
            character == '\r' || character == '\n' || character == '.' || character == ' '
        })
        .trim();
    if trimmed.is_empty() {
        format!("错误码 {code}（0x{code:08X}）")
    } else {
        format!("{trimmed}（错误码 {code}）")
    }
}

/// Sleep helper used by the settle / retry paths.
pub fn sleep_ms(milliseconds: u64) {
    std::thread::sleep(Duration::from_millis(milliseconds));
}

pub fn own_pid() -> u32 {
    std::process::id()
}

pub fn hwnd_to_u64(hwnd: HWND) -> u64 {
    hwnd as usize as u64
}

pub fn hwnd_from_u64(value: u64) -> HWND {
    value as usize as HWND
}

// ── Clipboard lock ────────────────────────────────────────────────────────────

/// RAII `OpenClipboard` / `CloseClipboard` pairing.
pub struct ClipboardLock {
    closed: bool,
}

impl ClipboardLock {
    /// Try to open the clipboard, waiting `delays_ms` before each retry.
    ///
    /// The first entry is normally `0` so the first attempt happens immediately;
    /// an empty slice still performs exactly one attempt.
    pub fn open_with(owner: HWND, delays_ms: &[u64]) -> Result<Self, String> {
        let attempts: &[u64] = if delays_ms.is_empty() {
            &[0]
        } else {
            delays_ms
        };
        let mut last_error_code = 0u32;
        for (index, delay) in attempts.iter().enumerate() {
            if index > 0 && *delay > 0 {
                sleep_ms(*delay);
            }
            // SAFETY: OpenClipboard only borrows the window handle for the duration
            // of the call; the lock is released in `close`/`Drop`.
            if unsafe { OpenClipboard(owner) } != 0 {
                return Ok(Self { closed: false });
            }
            last_error_code = last_error();
        }
        Err(format!(
            "系统剪贴板暂时不可用：{}",
            error_text(last_error_code)
        ))
    }

    /// Current clipboard sequence number while the clipboard is locked.
    pub fn sequence(&self) -> u32 {
        // SAFETY: read-only query, no pointer arguments.
        unsafe { GetClipboardSequenceNumber() }
    }

    /// Release the lock and report a failure (never leaves it silently open).
    pub fn close(mut self) -> Result<(), String> {
        self.closed = true;
        // SAFETY: the lock was acquired by `open_with` on this thread.
        if unsafe { CloseClipboard() } != 0 {
            Ok(())
        } else {
            Err(format!("无法关闭系统剪贴板：{}", error_text(last_error())))
        }
    }
}

impl Drop for ClipboardLock {
    fn drop(&mut self) {
        if !self.closed {
            // SAFETY: best effort cleanup for early returns.
            unsafe {
                CloseClipboard();
            }
        }
    }
}

/// Sequence number without an open lock.
pub fn clipboard_sequence() -> u32 {
    // SAFETY: read-only query, no pointer arguments.
    unsafe { GetClipboardSequenceNumber() }
}

/// Read one format into a freshly allocated `Vec` (bounded by `max_bytes`).
pub fn clipboard_bytes(format: u32, max_bytes: usize) -> Option<Vec<u8>> {
    // SAFETY: GetClipboardData returns a handle owned by the clipboard. The data
    // is only read while the clipboard is locked by the caller and the global
    // memory block is unlocked again before returning.
    unsafe {
        let handle: HANDLE = GetClipboardData(format);
        if handle.is_null() {
            return None;
        }
        let size = GlobalSize(handle);
        if size == 0 || size > max_bytes {
            return None;
        }
        let pointer = GlobalLock(handle);
        if pointer.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(pointer as *const u8, size).to_vec();
        GlobalUnlock(handle);
        Some(bytes)
    }
}

/// Enumerate every format currently present on the clipboard.
pub fn clipboard_formats() -> Vec<u32> {
    let mut formats = Vec::new();
    let mut format = 0u32;
    // SAFETY: EnumClipboardFormats is a read-only enumerator; the clipboard must
    // be locked by the caller. The loop is bounded to avoid a hostile format list.
    unsafe {
        for _ in 0..1024 {
            format = EnumClipboardFormats(format);
            if format == 0 {
                break;
            }
            formats.push(format);
        }
    }
    formats
}

/// Registered name of a clipboard format (standard `CF_*` names as fallback).
pub fn clipboard_format_name(format: u32) -> String {
    let mut buffer = [0u16; 128];
    // SAFETY: the buffer is valid for `buffer.len()` UTF-16 code units.
    let length =
        unsafe { GetClipboardFormatNameW(format, buffer.as_mut_ptr(), buffer.len() as i32) };
    if length > 0 {
        return from_wide(&buffer[..length as usize]);
    }
    match format {
        1 => "CF_TEXT".to_string(),
        7 => "CF_OEMTEXT".to_string(),
        8 => "CF_DIB".to_string(),
        13 => "CF_UNICODETEXT".to_string(),
        15 => "CF_HDROP".to_string(),
        17 => "CF_DIBV5".to_string(),
        _ => String::new(),
    }
}

/// Registered clipboard formats used by ClipSoon (registered once per process).
#[derive(Debug)]
pub struct Formats {
    pub internal_write: u32,
    pub png: u32,
    pub csv: u32,
    pub html: u32,
    pub preferred_drop_effect: u32,
}

impl Formats {
    fn register(name: &str) -> u32 {
        let wide = to_wide(name);
        // SAFETY: `wide` is NUL terminated and only borrowed for the call.
        unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
    }
}

/// Lazily registered format ids.
pub fn formats() -> &'static Formats {
    static FORMATS: OnceLock<Formats> = OnceLock::new();
    FORMATS.get_or_init(|| Formats {
        internal_write: Formats::register(INTERNAL_WRITE_FORMAT),
        png: Formats::register("PNG"),
        csv: Formats::register(CSV_FORMAT_NAME),
        html: Formats::register(HTML_FORMAT_NAME),
        preferred_drop_effect: Formats::register(PREFERRED_DROP_EFFECT_FORMAT),
    })
}

// ── Global memory ownership ───────────────────────────────────────────────────

/// Allocate `GHND | GMEM_ZEROINIT` memory and copy `data` into it.
///
/// The returned handle is owned by the caller until `SetClipboardData` succeeds.
pub fn alloc_global(data: &[u8]) -> Result<HGLOBAL, String> {
    let size = data.len().max(1);
    // SAFETY: GHND allocates moveable, zero initialized memory of `size` bytes.
    let handle = unsafe { GlobalAlloc(GHND, size) };
    if handle.is_null() {
        return Err(format!(
            "无法为剪贴板内容分配内存：{}",
            error_text(last_error())
        ));
    }
    // SAFETY: the handle was just allocated; lock/copy/unlock is the documented
    // way to fill a moveable global block. The allocation is freed on failure.
    unsafe {
        let pointer = GlobalLock(handle);
        if pointer.is_null() {
            GlobalFree(handle);
            return Err(format!("无法锁定剪贴板内存：{}", error_text(last_error())));
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), pointer as *mut u8, data.len());
        GlobalUnlock(handle);
    }
    Ok(handle)
}

/// Free a global handle that was never handed to the clipboard.
pub fn free_global(handle: HGLOBAL) {
    if handle.is_null() {
        return;
    }
    // SAFETY: caller guarantees the handle was not transferred to the clipboard.
    unsafe {
        GlobalFree(handle);
    }
}

// ── Message-only window ───────────────────────────────────────────────────────

unsafe extern "system" fn def_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: forwarding to the default handler is always valid.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// A hidden `HWND_MESSAGE` window owned by the calling thread.
pub struct MessageWindow {
    hwnd: HWND,
    class_name: Vec<u16>,
}

impl MessageWindow {
    /// Register a class named `class_name` and create a message-only window.
    ///
    /// Classes are process-wide, so an already registered class (for example
    /// after a previous monitor restart) is accepted.
    pub fn create(class_name: &str, window_name: &str) -> Result<Self, String> {
        let class_wide = to_wide(class_name);
        let window_wide = to_wide(window_name);
        // SAFETY: GetModuleHandleW(NULL) returns the executable module handle.
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let window_class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(def_window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_wide.as_ptr(),
        };
        // SAFETY: `window_class` borrows `class_wide` which outlives the call.
        let atom = unsafe { RegisterClassW(&window_class) };
        if atom == 0 {
            let code = last_error();
            if code != ERROR_CLASS_ALREADY_EXISTS {
                return Err(format!("无法注册剪贴板监听窗口：{}", error_text(code)));
            }
        }
        // SAFETY: message-only window with no visible styles; the class and title
        // pointers are valid for the duration of the call.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_wide.as_ptr(),
                window_wide.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err(format!(
                "无法创建剪贴板监听窗口：{}",
                error_text(last_error())
            ));
        }
        Ok(Self {
            hwnd,
            class_name: class_wide,
        })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }
}

impl Drop for MessageWindow {
    fn drop(&mut self) {
        // SAFETY: destroying our own window; unregistering the class is best effort.
        unsafe {
            DestroyWindow(self.hwnd);
            let instance = GetModuleHandleW(std::ptr::null());
            UnregisterClassW(self.class_name.as_ptr(), instance);
        }
    }
}

/// Blocking `GetMessageW`; `None` on `WM_QUIT` or an error.
pub fn next_message() -> Option<MSG> {
    let mut message = MSG::default();
    // SAFETY: `message` is a valid writable MSG; a null HWND filter receives all
    // thread windows.
    let result = unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) };
    if result > 0 {
        Some(message)
    } else {
        None
    }
}

// ── Window / process queries ──────────────────────────────────────────────────

/// `(thread_id, process_id)` for a window.
pub fn window_thread_process_id(hwnd: HWND) -> (u32, u32) {
    let mut process_id = 0u32;
    // SAFETY: the out pointer is a valid `u32`.
    let thread_id = unsafe { GetWindowThreadProcessId(hwnd, &mut process_id) };
    (thread_id, process_id)
}

/// `GetGUIThreadInfo` for a GUI thread.
pub fn gui_thread_info(thread_id: u32) -> Option<GUITHREADINFO> {
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: cbSize is set and `info` is writable for the whole call.
    let ok = unsafe { GetGUIThreadInfo(thread_id, &mut info) };
    if ok == 0 {
        None
    } else {
        Some(info)
    }
}

/// Full image path of a process (`QueryFullProcessImageNameW`).
pub fn process_image_path(process_id: u32) -> Option<String> {
    if process_id == 0 {
        return None;
    }
    // SAFETY: OpenProcess only queries a handle; it is closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id);
        if handle.is_null() {
            if process_id == own_pid() {
                return current_module_path();
            }
            return None;
        }
        let mut buffer = vec![0u16; 32_768];
        let mut size = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size);
        CloseHandle(handle);
        if ok == 0 || size == 0 {
            if process_id == own_pid() {
                return current_module_path();
            }
            return None;
        }
        Some(from_wide(&buffer[..size as usize]))
    }
}

/// Full image path of the current process (`GetModuleFileNameW`).
pub fn current_module_path() -> Option<String> {
    let mut buffer = vec![0u16; 32_768];
    // SAFETY: NULL module handle means the current executable module.
    let length = unsafe {
        GetModuleFileNameW(
            std::ptr::null_mut(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
        )
    };
    if length == 0 {
        return None;
    }
    Some(from_wide(&buffer[..length as usize]))
}
