//! Windows clipboard capture, write, verification and plain text read.
//!
//! Capture uses a message-only window (`HWND_MESSAGE`) with
//! `AddClipboardFormatListener`; `WM_CLIPBOARDUPDATE` is combined with
//! `GetClipboardSequenceNumber()` so duplicate notifications collapse.
//!
//! Every `OpenClipboard` is paired with `CloseClipboard` through
//! [`ClipboardLock`], including all error paths.

use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{HGLOBAL, HWND};
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable,
    RemoveClipboardFormatListener, SetClipboardData,
};
use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PostQuitMessage, WM_CLIPBOARDUPDATE, WM_DESTROY,
};

use super::pure::{
    bmp_from_dib, bmp_to_rgba, build_dropfiles, can_include_history_value, copy_drop_effect,
    csv_to_tabular_text, decode_legacy_text, decode_utf16le, encode_ascii_nul, encode_utf16le_nul,
    html_to_tabular_text, internal_marker_matches, is_can_include_history_name, is_csv_format_name,
    is_html_format_name, is_png, is_private_marker_name, is_spreadsheet_format_name,
    normalize_newlines_to_crlf, png_dimensions, MAX_FILE_COUNT, MAX_FILE_PATH_CHARS,
    MAX_IMAGE_BYTES, MAX_TEXT_BYTES,
};
use super::win32::{
    alloc_global, clipboard_bytes, clipboard_format_name, clipboard_formats, clipboard_sequence,
    error_text, formats, free_global, from_wide, last_error, next_message, own_pid, sleep_ms,
    ClipboardLock, Formats, MessageWindow,
};
use crate::model::ClipKind;
use crate::platform::{Captured, ClipSink, MonitorControl, Payload, WriteReceipt};

const CF_TEXT: u32 = 1;
const CF_OEMTEXT: u32 = 7;
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

/// Wait after `WM_CLIPBOARDUPDATE` before reading (backend-spec §1.2).
const SETTLE_MS: u64 = 70;
/// Exponential backoff for a busy clipboard: 80 / 160 / 320 / 640 / 1000 ms.
const RETRY_DELAYS_MS: [u64; 5] = [80, 160, 320, 640, 1000];
/// `OpenClipboard` retry delays for writes: 0 / 5 / 15 / 30 ms.
const WRITE_OPEN_DELAYS_MS: [u64; 4] = [0, 5, 15, 30];
/// `OpenClipboard` retry delays for verification reads.
const VERIFY_OPEN_DELAYS_MS: [u64; 3] = [0, 5, 15];

/// Remember which kind was written for a request id so `verify_payload` can
/// check the payload format even though [`WriteReceipt`] carries no kind.
static LAST_WRITE: Mutex<Option<(String, ClipKind)>> = Mutex::new(None);

// ── Capture ───────────────────────────────────────────────────────────────────

/// Start the clipboard monitor (idempotent; the first result is cached).
pub fn start_clipboard_monitor(sink: ClipSink, control: Arc<MonitorControl>) -> Result<(), String> {
    static START: Mutex<Option<Result<(), String>>> = Mutex::new(None);
    let mut started = START
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(result) = started.as_ref() {
        return result.clone();
    }

    let (sender, receiver) = std::sync::mpsc::channel::<Result<(), String>>();
    let thread_sink = sink.clone();
    let thread_control = control.clone();
    let spawned = std::thread::Builder::new()
        .name("clipsoon-clipboard-monitor".into())
        .spawn(move || monitor_thread(thread_sink, thread_control, sender));

    let result = match spawned {
        Err(error) => Err(format!("无法启动剪贴板监听线程：{error}")),
        Ok(_handle) => match receiver.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(result) => result,
            Err(_) => Err("剪贴板监听启动超时".into()),
        },
    };
    // Only a working monitor is cached; a failed start stays retryable.
    if result.is_ok() {
        *started = Some(result.clone());
    }
    result
}

fn monitor_thread(
    sink: ClipSink,
    control: Arc<MonitorControl>,
    startup: std::sync::mpsc::Sender<Result<(), String>>,
) {
    let class_name = format!("ClipSoonClipboardHost-{}", own_pid());
    let window = match MessageWindow::create(&class_name, "ClipSoon Clipboard Host") {
        Ok(window) => window,
        Err(error) => {
            let _ = startup.send(Err(error));
            return;
        }
    };
    let hwnd = window.hwnd();

    // SAFETY: `hwnd` is our live message-only window.
    if unsafe { AddClipboardFormatListener(hwnd) } == 0 {
        let _ = startup.send(Err(format!(
            "无法监听剪贴板变化：{}",
            error_text(last_error())
        )));
        return;
    }
    let _ = startup.send(Ok(()));

    let mut last_sequence = clipboard_sequence();
    while let Some(message) = next_message() {
        if message.message == WM_CLIPBOARDUPDATE {
            let sequence = clipboard_sequence();
            if sequence == 0 || sequence == last_sequence {
                continue;
            }
            if control.is_paused() {
                // Only advance the baseline while paused (no capture, no toast).
                last_sequence = sequence;
                continue;
            }
            if control.take_ignored(sequence as i64) {
                last_sequence = sequence;
                continue;
            }
            sleep_ms(SETTLE_MS);
            match capture_with_retry(hwnd, &control) {
                CaptureAttempt::Captured(captured, sequence) => {
                    last_sequence = sequence;
                    // A panicking sink must not take the monitor thread down.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        sink(captured);
                    }));
                }
                CaptureAttempt::Skipped(sequence) => last_sequence = sequence,
                CaptureAttempt::Unavailable => last_sequence = clipboard_sequence(),
            }
        } else if message.message == WM_DESTROY {
            // SAFETY: the window is still alive while handling its own message.
            unsafe {
                RemoveClipboardFormatListener(hwnd);
                PostQuitMessage(0);
            }
        }
    }
    // SAFETY: best effort cleanup after the message loop ends.
    unsafe {
        RemoveClipboardFormatListener(hwnd);
    }
}

enum CaptureAttempt {
    Captured(Captured, u32),
    Skipped(u32),
    Unavailable,
}

enum CaptureOutcome {
    Captured(Captured, u32),
    Skipped(u32),
    Busy,
    Unavailable,
}

fn capture_with_retry(hwnd: HWND, control: &MonitorControl) -> CaptureAttempt {
    let mut attempt = 0usize;
    loop {
        match capture_once(hwnd, control) {
            CaptureOutcome::Captured(captured, sequence) => {
                return CaptureAttempt::Captured(captured, sequence)
            }
            CaptureOutcome::Skipped(sequence) => return CaptureAttempt::Skipped(sequence),
            CaptureOutcome::Unavailable => return CaptureAttempt::Unavailable,
            CaptureOutcome::Busy => {
                if attempt >= RETRY_DELAYS_MS.len() {
                    return CaptureAttempt::Unavailable;
                }
                sleep_ms(RETRY_DELAYS_MS[attempt]);
                attempt += 1;
            }
        }
    }
}

fn capture_once(hwnd: HWND, control: &MonitorControl) -> CaptureOutcome {
    let Ok(lock) = ClipboardLock::open_with(hwnd, &[0]) else {
        return CaptureOutcome::Busy;
    };
    let sequence = lock.sequence();
    if sequence == 0 {
        let _ = lock.close();
        return CaptureOutcome::Unavailable;
    }
    if control.is_paused() {
        let _ = lock.close();
        return CaptureOutcome::Skipped(sequence);
    }
    if control.take_ignored(sequence as i64) {
        let _ = lock.close();
        return CaptureOutcome::Skipped(sequence);
    }
    let captured = read_clipboard_locked();
    let closed = lock.close().is_ok();
    if !closed {
        return CaptureOutcome::Unavailable;
    }
    match captured {
        Some(captured) => CaptureOutcome::Captured(captured, sequence),
        None => CaptureOutcome::Skipped(sequence),
    }
}

/// Read the current clipboard content with the clipboard already locked.
///
/// Returns `None` for private content, our own write marker, unsupported or
/// over-limit payloads: those are all skipped silently.
fn read_clipboard_locked() -> Option<Captured> {
    let formats = formats();

    // Our own write: never re-capture it (backend-spec §1.2).
    if format_available(formats.internal_write) {
        return None;
    }
    if clipboard_is_private() {
        return None;
    }

    // 1. CF_HDROP file lists win over text and images.
    if format_available(CF_HDROP) {
        if let Some(captured) = read_files_locked() {
            return Some(captured);
        }
    }

    // 2. Spreadsheet formats are read through the text pipeline first so Excel
    //    selections keep their cell structure.
    let has_spreadsheet = spreadsheet_format_present();
    if has_spreadsheet {
        if let Some(text) = read_text_locked() {
            return Some(Captured::text(text));
        }
    }

    // 3. Images: PNG → CF_DIBV5 → CF_DIB.
    if let Some(captured) = read_image_locked(formats) {
        return Some(captured);
    }

    // 4. Plain text.
    read_text_locked().map(Captured::text)
}

/// Privacy / exclusion check. Must be called with the clipboard locked.
///
/// Hard markers win even when another format declares "include in history";
/// `CanIncludeInClipboardHistory` only excludes when its value is unreadable or
/// entirely zero (backend-spec §1.2).
fn clipboard_is_private() -> bool {
    let formats = formats();
    if format_available(formats.internal_write) {
        return true;
    }
    for format in clipboard_formats() {
        let name = clipboard_format_name(format).to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        if is_private_marker_name(&name) {
            return true;
        }
        if is_can_include_history_name(&name) {
            let allowed = match clipboard_bytes(format, 4096) {
                Some(bytes) => can_include_history_value(&bytes),
                None => false,
            };
            if !allowed {
                return true;
            }
        }
    }
    false
}

fn spreadsheet_format_present() -> bool {
    let formats = formats();
    if format_available(formats.csv) {
        return true;
    }
    clipboard_formats().iter().any(|format| {
        let name = clipboard_format_name(*format).to_ascii_lowercase();
        !name.is_empty() && is_spreadsheet_format_name(&name)
    })
}

fn hdrop_file_count() -> u32 {
    // SAFETY: CF_HDROP data is a live HDROP while the clipboard is locked.
    let handle = unsafe { GetClipboardData(CF_HDROP) };
    if handle.is_null() {
        return 0;
    }
    let hdrop: HDROP = handle as HDROP;
    // SAFETY: iFile = 0xFFFFFFFF asks for the file count.
    unsafe { DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0) }
}

fn read_files_locked() -> Option<Captured> {
    let count = hdrop_file_count();
    if count == 0 || count as usize > MAX_FILE_COUNT {
        return None;
    }
    let hdrop: HDROP = unsafe { GetClipboardData(CF_HDROP) } as HDROP;
    let mut files = Vec::with_capacity(count as usize);
    for index in 0..count {
        // SAFETY: NULL buffer + 0 length returns the required character count.
        let length = unsafe { DragQueryFileW(hdrop, index, std::ptr::null_mut(), 0) };
        if length == 0 {
            continue;
        }
        if length as usize > MAX_FILE_PATH_CHARS {
            return None;
        }
        let mut buffer = vec![0u16; length as usize + 1];
        // SAFETY: the buffer holds `length + 1` UTF-16 units.
        let written =
            unsafe { DragQueryFileW(hdrop, index, buffer.as_mut_ptr(), buffer.len() as u32) };
        if written == 0 {
            continue;
        }
        files.push(from_wide(&buffer[..written as usize]));
    }
    if files.is_empty() {
        None
    } else {
        Some(Captured::files(files))
    }
}

fn read_image_locked(formats: &Formats) -> Option<Captured> {
    // PNG registered format: use the raw bytes and read the IHDR dimensions.
    if format_available(formats.png) {
        if let Some(bytes) = clipboard_bytes(formats.png, MAX_IMAGE_BYTES) {
            if let Some((width, height)) = png_dimensions(&bytes) {
                return Some(Captured::image(bytes, width as i64, height as i64));
            }
        }
    }

    // CF_DIBV5 then CF_DIB: wrap into a BMP and decode to RGBA before encoding PNG.
    for format in [CF_DIBV5, CF_DIB] {
        if !format_available(format) {
            continue;
        }
        let Some(dib) = clipboard_bytes(format, MAX_IMAGE_BYTES) else {
            continue;
        };
        let Ok(bmp) = bmp_from_dib(&dib) else {
            continue;
        };
        let Ok((rgba, width, height)) = bmp_to_rgba(&bmp) else {
            continue;
        };
        let Ok(png) = encode_png(&rgba, width, height) else {
            continue;
        };
        return Some(Captured::image(png, width as i64, height as i64));
    }
    None
}

fn read_text_locked() -> Option<String> {
    // 1. CF_UNICODETEXT
    if let Some(text) = read_unicode_text_locked() {
        return Some(text);
    }
    // 2. Csv
    if let Some(text) = read_csv_locked() {
        return Some(text);
    }
    // 3. HTML Format
    if let Some(text) = read_html_locked() {
        return Some(text);
    }
    // 4. CF_TEXT
    if let Some(text) = read_legacy_text_locked(CF_TEXT) {
        return Some(text);
    }
    // 5. CF_OEMTEXT
    read_legacy_text_locked(CF_OEMTEXT)
}

fn read_unicode_text_locked() -> Option<String> {
    if !format_available(CF_UNICODETEXT) {
        return None;
    }
    let bytes = clipboard_bytes(CF_UNICODETEXT, MAX_TEXT_BYTES)?;
    let text = decode_utf16le(&bytes);
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn read_csv_locked() -> Option<String> {
    let format = format_by_name_or_id(formats().csv, is_csv_format_name)?;
    let bytes = clipboard_bytes(format, MAX_TEXT_BYTES)?;
    let raw = decode_text_payload(&bytes);
    csv_to_tabular_text(&raw)
        .ok()
        .filter(|text| !text.is_empty())
}

fn read_html_locked() -> Option<String> {
    let format = format_by_name_or_id(formats().html, is_html_format_name)?;
    let bytes = clipboard_bytes(format, MAX_TEXT_BYTES)?;
    let raw = decode_text_payload(&bytes);
    let text = html_to_tabular_text(&raw);
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn read_legacy_text_locked(format: u32) -> Option<String> {
    if !format_available(format) {
        return None;
    }
    let bytes = clipboard_bytes(format, MAX_TEXT_BYTES)?;
    let text = decode_legacy_text(&bytes);
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn format_by_name_or_id(id: u32, predicate: impl Fn(&str) -> bool) -> Option<u32> {
    if id != 0 && format_available(id) {
        return Some(id);
    }
    clipboard_formats().into_iter().find(|format| {
        let name = clipboard_format_name(*format).to_ascii_lowercase();
        !name.is_empty() && predicate(&name)
    })
}

fn decode_text_payload(bytes: &[u8]) -> String {
    let trimmed = trim_trailing_nul(bytes);
    match std::str::from_utf8(trimmed) {
        Ok(text) => text.to_string(),
        Err(_) => decode_legacy_text(trimmed),
    }
}

fn trim_trailing_nul(bytes: &[u8]) -> &[u8] {
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == 0 {
        end -= 1;
    }
    &bytes[..end]
}

fn format_available(format: u32) -> bool {
    if format == 0 {
        return false;
    }
    // SAFETY: read-only query, no pointer arguments.
    (unsafe { IsClipboardFormatAvailable(format) }) != 0
}

fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut output, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|error| format!("无法编码剪贴板图片：{error}"))?;
        writer
            .write_image_data(rgba)
            .map_err(|error| format!("无法编码剪贴板图片：{error}"))?;
    }
    Ok(output)
}

// ── Write ─────────────────────────────────────────────────────────────────────

/// Write a payload to the clipboard as one transaction.
///
/// Every format is allocated before `EmptyClipboard`; if any `SetClipboardData`
/// fails the clipboard is emptied again and handles that were not transferred are
/// freed. After success the system owns the memory (never free it).
pub fn write_payload(payload: &Payload, request_id: &str) -> Result<WriteReceipt, String> {
    let entries = build_entries(payload, request_id)?;
    let lock = ClipboardLock::open_with(std::ptr::null_mut(), &WRITE_OPEN_DELAYS_MS)?;
    let before = lock.sequence();

    // SAFETY: the clipboard is locked by this thread.
    if unsafe { EmptyClipboard() } == 0 {
        let error = format!("无法清空系统剪贴板：{}", error_text(last_error()));
        let _ = lock.close();
        return Err(error);
    }

    let mut handles: Vec<(u32, HGLOBAL)> = Vec::with_capacity(entries.len());
    for (format, data) in &entries {
        match alloc_global(data) {
            Ok(handle) => handles.push((*format, handle)),
            Err(error) => {
                for (_, pending) in handles.drain(..) {
                    free_global(pending);
                }
                // SAFETY: undo the `EmptyClipboard` above.
                unsafe {
                    EmptyClipboard();
                }
                let _ = lock.close();
                return Err(error);
            }
        }
    }

    let mut failure: Option<String> = None;
    for (index, (format, handle)) in handles.iter().enumerate() {
        // SAFETY: registered format id + global memory handle. On success the
        // system owns the memory and we must not free it.
        if unsafe { SetClipboardData(*format, *handle) }.is_null() {
            failure = Some(format!("无法写入系统剪贴板：{}", error_text(last_error())));
            for (_, pending) in handles.iter().skip(index) {
                free_global(*pending);
            }
            break;
        }
    }

    if let Some(error) = failure {
        // SAFETY: roll the transaction back; the system already freed the
        // handles transferred before the failure.
        unsafe {
            EmptyClipboard();
        }
        let _ = lock.close();
        return Err(error);
    }

    lock.close()?;

    let sequence = clipboard_sequence();
    if sequence == 0 || sequence == before {
        return Err("系统剪贴板序号未前进".into());
    }
    remember_write_kind(request_id, payload.kind());
    Ok(WriteReceipt {
        request_id: request_id.to_string(),
        sequence: Some(sequence as i64),
    })
}

fn build_entries(payload: &Payload, request_id: &str) -> Result<Vec<(u32, Vec<u8>)>, String> {
    validate_request_id(request_id)?;
    let formats = formats();
    if formats.internal_write == 0 {
        return Err("无法注册剪贴板标记格式".into());
    }

    let mut entries: Vec<(u32, Vec<u8>)> = Vec::new();
    match payload {
        Payload::Text(text) => {
            if text.is_empty() {
                return Err("剪贴板文本为空".into());
            }
            if text.contains('\0') {
                return Err("剪贴板文本包含空字符".into());
            }
            let normalized = normalize_newlines_to_crlf(text);
            let data = encode_utf16le_nul(&normalized);
            if data.len() > MAX_TEXT_BYTES {
                return Err("剪贴板文本超过大小上限".into());
            }
            entries.push((CF_UNICODETEXT, data));
        }
        Payload::Files(files) => {
            let data = build_dropfiles(files)?;
            entries.push((CF_HDROP, data));
            entries.push((formats.preferred_drop_effect, copy_drop_effect().to_vec()));
        }
        Payload::Image { png, width, height } => {
            if !is_png(png) {
                return Err("剪贴板 PNG 数据不合法".into());
            }
            if png.len() > MAX_IMAGE_BYTES {
                return Err("剪贴板图片超过大小上限".into());
            }
            if png_dimensions(png).is_none() {
                return Err("剪贴板 PNG 无法解码".into());
            }
            // Callers pass the metrics from the history row; the PNG IHDR wins.
            let _ = (width, height);
            let dib = png_to_dibv5(png)?;
            entries.push((formats.png, png.clone()));
            entries.push((CF_DIBV5, dib));
        }
    }
    // The marker makes the write recognisable by the capture path and by verify.
    entries.push((formats.internal_write, encode_ascii_nul(request_id)));
    Ok(entries)
}

fn validate_request_id(request_id: &str) -> Result<(), String> {
    if request_id.is_empty()
        || request_id.len() > 256
        || !request_id.is_ascii()
        || request_id.contains('\0')
    {
        return Err("Windows 剪贴板请求标识不合法".into());
    }
    Ok(())
}

fn remember_write_kind(request_id: &str, kind: ClipKind) {
    let mut last = LAST_WRITE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *last = Some((request_id.to_string(), kind));
}

fn last_written_kind(request_id: &str) -> Option<ClipKind> {
    LAST_WRITE.lock().ok().and_then(|last| {
        last.as_ref()
            .and_then(|(id, kind)| (id == request_id).then_some(*kind))
    })
}

/// Convert PNG bytes into a bottom-up 32bpp `BITMAPV5HEADER` DIB.
fn png_to_dibv5(png_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let (rgba, width, height) = decode_png(png_bytes)?;
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "图片尺寸超出 Windows 剪贴板限制".to_string())?;
    if rgba.len() < expected {
        return Err("图片像素缓冲区不完整".into());
    }
    byte_size_limit(width, height)?;

    let mut dib = Vec::with_capacity(124 + expected);
    dib.extend_from_slice(&124u32.to_le_bytes()); // bV5Size
    dib.extend_from_slice(&(width as i32).to_le_bytes()); // bV5Width
    dib.extend_from_slice(&(height as i32).to_le_bytes()); // bV5Height (bottom-up)
    dib.extend_from_slice(&1u16.to_le_bytes()); // bV5Planes
    dib.extend_from_slice(&32u16.to_le_bytes()); // bV5BitCount
    dib.extend_from_slice(&0u32.to_le_bytes()); // bV5Compression = BI_RGB
    dib.extend_from_slice(&(expected as u32).to_le_bytes()); // bV5SizeImage
    dib.extend_from_slice(&2835i32.to_le_bytes()); // bV5XPelsPerMeter
    dib.extend_from_slice(&2835i32.to_le_bytes()); // bV5YPelsPerMeter
    dib.extend_from_slice(&0u32.to_le_bytes()); // bV5ClrUsed
    dib.extend_from_slice(&0u32.to_le_bytes()); // bV5ClrImportant
    dib.extend_from_slice(&0x00FF_0000u32.to_le_bytes()); // bV5RedMask
    dib.extend_from_slice(&0x0000_FF00u32.to_le_bytes()); // bV5GreenMask
    dib.extend_from_slice(&0x0000_00FFu32.to_le_bytes()); // bV5BlueMask
    dib.extend_from_slice(&0xFF00_0000u32.to_le_bytes()); // bV5AlphaMask
    dib.extend_from_slice(&0x7352_4742u32.to_le_bytes()); // bV5CSType = LCS_sRGB
                                                          // The remaining V5 fields (endpoints / gamma / intent / profile) stay zero.
    dib.resize(124, 0);

    for row in (0..height as usize).rev() {
        let start = row * width as usize * 4;
        let end = start + width as usize * 4;
        for pixel in rgba[start..end].chunks_exact(4) {
            dib.push(pixel[2]);
            dib.push(pixel[1]);
            dib.push(pixel[0]);
            dib.push(pixel[3]);
        }
    }
    Ok(dib)
}

fn byte_size_limit(width: u32, height: u32) -> Result<(), String> {
    const WINDOWS_BITMAP_PIXEL_MAX_BYTES: usize = 128 * 1024 * 1024;
    let bytes = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if bytes > WINDOWS_BITMAP_PIXEL_MAX_BYTES {
        return Err("图片尺寸超出 Windows 剪贴板限制".into());
    }
    Ok(())
}

fn decode_png(png_bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder
        .read_info()
        .map_err(|error| format!("剪贴板 PNG 无法解码：{error}"))?;
    let mut buffer = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| format!("剪贴板 PNG 无法解码：{error}"))?;
    let data = &buffer[..info.buffer_size()];
    let pixels = (info.width as usize)
        .checked_mul(info.height as usize)
        .ok_or_else(|| "图片尺寸超出 Windows 剪贴板限制".to_string())?;
    let mut rgba = Vec::with_capacity(pixels.saturating_mul(4));
    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(data),
        png::ColorType::Rgb => {
            for pixel in data.chunks_exact(3) {
                rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 0xFF]);
            }
        }
        png::ColorType::Grayscale => {
            for value in data {
                rgba.extend_from_slice(&[*value, *value, *value, 0xFF]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for pixel in data.chunks_exact(2) {
                rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
            }
        }
        png::ColorType::Indexed => {
            return Err("剪贴板 PNG 无法解码：不支持的调色板格式".into());
        }
    }
    Ok((rgba, info.width, info.height))
}

// ── Verify ────────────────────────────────────────────────────────────────────

/// Confirm a write: sequence advanced, our marker matches and the payload format
/// is still readable. A reader may synthesise compatible formats and bump the
/// sequence, so identity is re-checked on the new sequence up to 4 times.
pub fn verify_payload(receipt: &WriteReceipt) -> bool {
    if receipt.request_id.is_empty() {
        return false;
    }
    let formats = formats();
    let kind = last_written_kind(&receipt.request_id);
    for attempt in 0..4 {
        if attempt > 0 {
            sleep_ms(15);
        }
        let Ok(lock) = ClipboardLock::open_with(std::ptr::null_mut(), &VERIFY_OPEN_DELAYS_MS)
        else {
            continue;
        };
        let sequence = lock.sequence();
        if sequence == 0 {
            let _ = lock.close();
            continue;
        }
        let marker = clipboard_bytes(formats.internal_write, 64 * 1024).unwrap_or_default();
        let payload_present = payload_present_locked(kind, formats);
        let sequence_after = lock.sequence();
        let closed = lock.close().is_ok();
        let sequence_now = clipboard_sequence();
        if !closed {
            continue;
        }
        if sequence != sequence_after || sequence != sequence_now {
            // The clipboard changed while verifying: retry on the new sequence.
            continue;
        }
        let marker_ok = internal_marker_matches(&marker, &receipt.request_id);
        let advanced = receipt
            .sequence
            .map(|expected| expected <= 0 || sequence as i64 >= expected)
            .unwrap_or(true);
        if marker_ok && payload_present && advanced {
            return true;
        }
    }
    false
}

/// Confirm the payload is still readable with content, not just a format flag.
/// Must be called with the clipboard locked.
fn payload_present_locked(kind: Option<ClipKind>, formats: &Formats) -> bool {
    let text_ok = || {
        clipboard_bytes(CF_UNICODETEXT, MAX_TEXT_BYTES)
            .map(|bytes| !decode_utf16le(&bytes).is_empty())
            .unwrap_or(false)
    };
    let files_ok = || {
        let count = hdrop_file_count();
        count > 0 && count as usize <= MAX_FILE_COUNT
    };
    let image_ok = || {
        if format_available(formats.png) {
            if let Some(bytes) = clipboard_bytes(formats.png, MAX_IMAGE_BYTES) {
                if png_dimensions(&bytes).is_some() {
                    return true;
                }
            }
        }
        format_available(CF_DIBV5) || format_available(CF_DIB)
    };
    match kind {
        Some(ClipKind::Text) => text_ok(),
        Some(ClipKind::Files) => files_ok(),
        Some(ClipKind::Image) => image_ok(),
        None => text_ok() || files_ok() || image_ok(),
    }
}

// ── Plain text read ───────────────────────────────────────────────────────────

/// Read the current `CF_UNICODETEXT` value (used by pure text compatibility).
pub fn read_text() -> Option<String> {
    for attempt in 0..3 {
        if attempt > 0 {
            sleep_ms(20);
        }
        let Ok(lock) = ClipboardLock::open_with(std::ptr::null_mut(), &[0]) else {
            continue;
        };
        let text = read_unicode_text_locked();
        if lock.close().is_err() {
            continue;
        }
        if let Some(text) = text {
            return Some(text);
        }
    }
    None
}

// ── Helpers used by the pure text compatibility worker ────────────────────────

/// True when our own write marker is present (clipboard must be locked).
pub(crate) fn internal_marker_present() -> bool {
    format_available(formats().internal_write)
}

/// True when the clipboard carries private content (clipboard must be locked).
pub(crate) fn private_content_present() -> bool {
    clipboard_is_private()
}

/// True when the clipboard carries a file list (clipboard must be locked).
pub(crate) fn files_present() -> bool {
    format_available(CF_HDROP)
}

/// Read only text formats (clipboard must be locked); `None` for images / files.
pub(crate) fn read_text_formats_locked() -> Option<String> {
    read_text_locked()
}
