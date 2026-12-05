//! `NSPasteboard` capture and write path (spec §1.1, §3.4 verify, §3.5).
//!
//! Capture runs on a dedicated thread and polls `changeCount()` every 220 ms;
//! the pasteboard never leaves that thread. Write/verify are called from the
//! sender thread and each acquire their own autorelease pool.

use super::{
    imageio, with_autorelease_pool, MAX_IMAGE_BYTES, MAX_TEXT_BYTES, POLL_INTERVAL,
    REQUEST_MARKER_TYPE, RETRY_DELAYS, SETTLE_DELAY,
};
use crate::platform::{Captured, ClipSink, MonitorControl, Payload, WriteReceipt};
use objc2::rc::Retained;
use objc2::ClassType;
#[allow(deprecated)]
use objc2_app_kit::{
    NSFilenamesPboardType, NSPasteboard, NSPasteboardType, NSPasteboardTypeFileURL,
    NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF, NSStringPboardType,
};
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Guards against a second monitor thread when the app calls the starter twice.
static MONITOR_STARTED: AtomicBool = AtomicBool::new(false);

/// Outcome of one read attempt, used to decide whether a retry is worthwhile.
enum Capture {
    Captured(Captured),
    /// Nothing recordable (privacy marker, unsupported format, empty content).
    Nothing,
    /// The pasteboard advertised content that could not be materialised.
    Failed,
}

/// Result of reading the plain text representation.
enum BoardText {
    Text(String),
    Empty,
    Oversize,
    Missing,
}

/// Spawn the pasteboard poll thread. Idempotent: a second call is a no-op.
pub fn start_clipboard_monitor(sink: ClipSink, control: Arc<MonitorControl>) -> Result<(), String> {
    if MONITOR_STARTED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let spawned = std::thread::Builder::new()
        .name("clipsoon-clipboard".into())
        .spawn(move || {
            // Baseline: whatever is already on the pasteboard must not be
            // recorded retroactively (same as `sync_cursor`, §1.1).
            let mut cursor =
                with_autorelease_pool(|| NSPasteboard::generalPasteboard().changeCount());
            loop {
                std::thread::sleep(POLL_INTERVAL);
                // A panic while reading a hostile pasteboard must not kill the
                // monitor, so every iteration is isolated.
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    poll_once(&mut cursor, &control, &sink);
                }));
            }
        });
    if let Err(error) = spawned {
        MONITOR_STARTED.store(false, Ordering::SeqCst);
        return Err(format!("无法启动剪贴板监听：{error}"));
    }
    Ok(())
}

/// One poll iteration: compare the sequence, apply the suppression rules, wait
/// for the writer to settle and then read the pasteboard.
fn poll_once(cursor: &mut isize, control: &MonitorControl, sink: &ClipSink) {
    with_autorelease_pool(|| {
        let board = NSPasteboard::generalPasteboard();
        let sequence = board.changeCount();
        if sequence == *cursor {
            return;
        }
        *cursor = sequence;
        // Our own write: the sender already registered the new changeCount.
        if control.take_ignored(sequence as i64) {
            return;
        }
        // Belt and braces: every payload we write carries this private type.
        if has_request_marker(&board) {
            return;
        }
        // Privacy markers are skipped silently, without user feedback.
        if is_private(&board) {
            return;
        }
        // Paused capture only advances the baseline.
        if control.is_paused() {
            return;
        }

        std::thread::sleep(SETTLE_DELAY);
        let board = NSPasteboard::generalPasteboard();
        let settled = board.changeCount();
        if settled != sequence {
            // The writer changed the pasteboard again while we waited; the next
            // poll picks up the stable value instead of a half-written one.
            *cursor = settled;
            let _ = control.take_ignored(settled as i64);
            return;
        }

        let mut attempt = 0usize;
        loop {
            if attempt > 0 {
                std::thread::sleep(RETRY_DELAYS[attempt - 1]);
            }
            match capture(&board) {
                Capture::Captured(captured) => {
                    sink(captured);
                    return;
                }
                Capture::Nothing => return,
                Capture::Failed => {
                    attempt += 1;
                    if attempt > RETRY_DELAYS.len() {
                        // The abstraction exposed to the app has no failure
                        // channel for captures, so give up silently and keep
                        // monitoring: the next change is handled normally.
                        return;
                    }
                }
            }
        }
    })
}

/// Read exactly one payload kind, in the spec order: files, image, text.
fn capture(board: &NSPasteboard) -> Capture {
    let files = read_file_paths(board);
    if !files.is_empty() {
        return Capture::Captured(Captured::files(files));
    }

    match read_image(board) {
        Ok(Some((png, width, height))) => {
            return Capture::Captured(Captured::image(png, width, height))
        }
        Ok(None) => {}
        Err(()) => return Capture::Failed,
    }

    // Only touch the text path when a text representation is advertised, so a
    // clipboard holding just HTML/RTF is skipped instead of retried.
    if has_type(board, text_type()) || has_type(board, legacy_string_type()) {
        return match read_board_text(board) {
            BoardText::Text(text) => Capture::Captured(Captured::text(text)),
            BoardText::Empty | BoardText::Oversize => Capture::Nothing,
            // Advertised but unreadable: worth one or two retries.
            BoardText::Missing => Capture::Failed,
        };
    }

    Capture::Nothing
}

/// Local file URLs on the pasteboard (`public.file-url` / `NSFilenamesPboardType`).
fn read_file_paths(board: &NSPasteboard) -> Vec<String> {
    let mut paths = Vec::new();

    // Preferred: file URL objects (one pasteboard item per file).
    let classes = NSArray::from_slice(&[NSURL::class()]);
    // SAFETY: `classes` only contains NSURL, which is a valid
    // `NSPasteboardReading` class, and `options` may be nil.
    let objects = unsafe { board.readObjectsForClasses_options(&classes, None) };
    if let Some(objects) = objects {
        for object in objects.to_vec() {
            let Ok(url) = object.downcast::<NSURL>() else {
                continue;
            };
            if !url.isFileURL() {
                continue;
            }
            if let Some(path) = url.path() {
                let path = path.to_string();
                if !path.is_empty() {
                    paths.push(path);
                }
            }
        }
    }
    if !paths.is_empty() {
        return paths;
    }

    // Legacy property list of absolute paths, still written by Finder.
    if let Some(plist) = board.propertyListForType(legacy_filenames_type()) {
        // `NSArray` without generic arguments is the only sound downcast target;
        // each element is then checked for `NSString` individually.
        if let Some(list) = plist.downcast_ref::<NSArray>() {
            for value in list.to_vec() {
                if let Some(value) = value.downcast_ref::<NSString>() {
                    let path = value.to_string();
                    if !path.is_empty() {
                        paths.push(path);
                    }
                }
            }
        }
    }
    if !paths.is_empty() {
        return paths;
    }

    // Last resort: a single `public.file-url` string.
    if let Some(value) = board.stringForType(file_url_type()) {
        if let Some(url) = NSURL::URLWithString(&value) {
            if let Some(path) = url.path() {
                let path = path.to_string();
                if !path.is_empty() {
                    paths.push(path);
                }
            }
        }
    }
    paths
}

/// PNG bytes plus pixel size, converting TIFF through ImageIO when needed.
///
/// `Err` means "the pasteboard advertised an image that could not be read"
/// (retryable); `Ok(None)` means "no bitmap image here".
fn read_image(board: &NSPasteboard) -> Result<Option<(Vec<u8>, i64, i64)>, ()> {
    if has_type(board, png_type()) {
        let data = board.dataForType(png_type()).ok_or(())?;
        let bytes = data.to_vec();
        if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
            return Ok(None);
        }
        if let Some((width, height)) = crate::imageutil::png_dimensions(&bytes) {
            return Ok(Some((bytes, i64::from(width), i64::from(height))));
        }
        // Advertised as PNG but not decodable; try TIFF below.
    }

    if has_type(board, tiff_type()) {
        let data = board.dataForType(tiff_type()).ok_or(())?;
        let bytes = data.to_vec();
        if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
            return Ok(None);
        }
        // PDF / HTML / vector payloads fail here and are skipped (§1.1).
        let Some(image) = imageio::to_png(&bytes) else {
            return Ok(None);
        };
        return Ok(Some((image.bytes, image.width, image.height)));
    }

    Ok(None)
}

/// Plain text body, respecting the 8 MiB cap.
fn read_board_text(board: &NSPasteboard) -> BoardText {
    let mut value = board.stringForType(text_type());
    if value.is_none() {
        value = board.stringForType(legacy_string_type());
    }
    let Some(value) = value else {
        return BoardText::Missing;
    };
    if value.len() > MAX_TEXT_BYTES {
        return BoardText::Oversize;
    }
    let text = value.to_string();
    if text.is_empty() {
        BoardText::Empty
    } else {
        BoardText::Text(text)
    }
}

/// Current plain text on the pasteboard.
pub fn read_text() -> Option<String> {
    with_autorelease_pool(
        || match read_board_text(&NSPasteboard::generalPasteboard()) {
            BoardText::Text(text) => Some(text),
            _ => None,
        },
    )
}

/// Write a payload and return the resulting pasteboard change count.
pub fn write_payload(payload: &Payload, request_id: &str) -> Result<WriteReceipt, String> {
    if request_id.is_empty() {
        return Err("无法写入系统剪贴板：请求标识为空".into());
    }
    with_autorelease_pool(|| write_payload_inner(payload, request_id))
}

fn write_payload_inner(payload: &Payload, request_id: &str) -> Result<WriteReceipt, String> {
    let board = NSPasteboard::generalPasteboard();
    let marker_type = NSString::from_str(REQUEST_MARKER_TYPE);
    let marker_value = NSData::with_bytes(request_id.as_bytes());

    let written = match payload {
        Payload::Text(text) => {
            let string = NSString::from_str(text);
            board.clearContents();
            let types = NSArray::from_slice(&[text_type(), &marker_type]);
            // SAFETY: a nil owner means the data is supplied immediately below.
            unsafe { board.declareTypes_owner(&types, None) };
            board.setString_forType(&string, text_type())
                && board.setData_forType(Some(&marker_value), &marker_type)
        }
        Payload::Files(paths) => {
            if paths.is_empty() {
                return Err("无法写入系统剪贴板：剪贴板文件列表为空".into());
            }
            let strings: Vec<Retained<NSString>> =
                paths.iter().map(|path| NSString::from_str(path)).collect();
            let list = NSArray::from_retained_slice(&strings);
            board.clearContents();
            let types =
                NSArray::from_slice(&[legacy_filenames_type(), file_url_type(), &marker_type]);
            // SAFETY: a nil owner means the data is supplied immediately below.
            unsafe { board.declareTypes_owner(&types, None) };
            // SAFETY: `list` has the documented `NSArray<NSString>` shape for
            // `NSFilenamesPboardType`.
            let mut written =
                unsafe { board.setPropertyList_forType(&list, legacy_filenames_type()) };
            // `public.file-url` holds one URL per pasteboard item, so through
            // the legacy single-item write only the first path is expressible.
            if let Some(first) = paths.first() {
                let url = NSURL::fileURLWithPath(&NSString::from_str(first));
                if let Some(absolute) = url.absoluteString() {
                    written = board.setString_forType(&absolute, file_url_type()) && written;
                }
            }
            written && board.setData_forType(Some(&marker_value), &marker_type)
        }
        Payload::Image { png, .. } => {
            if png.len() < 8 || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err("无法写入系统剪贴板：剪贴板 PNG 数据不合法".into());
            }
            if png.len() > MAX_IMAGE_BYTES {
                return Err("无法写入系统剪贴板：剪贴板图片大小不合法".into());
            }
            let png_value = NSData::with_bytes(png);
            board.clearContents();
            let types = NSArray::from_slice(&[png_type(), tiff_type(), &marker_type]);
            // SAFETY: a nil owner means the data is supplied immediately below.
            unsafe { board.declareTypes_owner(&types, None) };
            let mut written = board.setData_forType(Some(&png_value), png_type());
            if let Some(tiff) = imageio::to_tiff(png) {
                let tiff_value = NSData::with_bytes(&tiff);
                written = board.setData_forType(Some(&tiff_value), tiff_type()) && written;
            }
            written && board.setData_forType(Some(&marker_value), &marker_type)
        }
    };

    if !written {
        return Err("无法写入系统剪贴板".into());
    }

    Ok(WriteReceipt {
        request_id: request_id.to_string(),
        sequence: Some(board.changeCount() as i64),
    })
}

/// Verify that our write is still the current pasteboard content (§3.4).
pub fn verify_payload(receipt: &WriteReceipt) -> bool {
    with_autorelease_pool(|| verify_payload_inner(receipt))
}

fn verify_payload_inner(receipt: &WriteReceipt) -> bool {
    let board = NSPasteboard::generalPasteboard();
    if let Some(sequence) = receipt.sequence {
        if board.changeCount() as i64 != sequence {
            return false;
        }
    }

    let marker_type = NSString::from_str(REQUEST_MARKER_TYPE);
    let Some(marker) = board.dataForType(&marker_type) else {
        return false;
    };
    if marker.to_vec() != receipt.request_id.as_bytes() {
        return false;
    }

    // The matching payload type must still be readable.
    if let Some(text) = board.stringForType(text_type()) {
        if !text.is_empty() {
            return true;
        }
    }
    for data_type in [png_type(), tiff_type()] {
        if let Some(data) = board.dataForType(data_type) {
            if !data.is_empty() {
                return true;
            }
        }
    }
    if let Some(plist) = board.propertyListForType(legacy_filenames_type()) {
        if let Some(list) = plist.downcast_ref::<NSArray>() {
            if !list.is_empty() {
                return true;
            }
        }
    }
    if let Some(value) = board.stringForType(file_url_type()) {
        if !value.is_empty() {
            return true;
        }
    }
    false
}

// AppKit declares the pasteboard types as mutable C globals, hence the `unsafe`
// reads; the values themselves are immutable `NSString` singletons.

fn text_type() -> &'static NSPasteboardType {
    // SAFETY: AppKit owned immutable global.
    unsafe { NSPasteboardTypeString }
}

fn png_type() -> &'static NSPasteboardType {
    // SAFETY: AppKit owned immutable global.
    unsafe { NSPasteboardTypePNG }
}

fn tiff_type() -> &'static NSPasteboardType {
    // SAFETY: AppKit owned immutable global.
    unsafe { NSPasteboardTypeTIFF }
}

fn file_url_type() -> &'static NSPasteboardType {
    // SAFETY: AppKit owned immutable global.
    unsafe { NSPasteboardTypeFileURL }
}

#[allow(deprecated)]
fn legacy_filenames_type() -> &'static NSPasteboardType {
    // SAFETY: AppKit owned immutable global.
    unsafe { NSFilenamesPboardType }
}

#[allow(deprecated)]
fn legacy_string_type() -> &'static NSPasteboardType {
    // SAFETY: AppKit owned immutable global.
    unsafe { NSStringPboardType }
}

fn has_type(board: &NSPasteboard, wanted: &NSPasteboardType) -> bool {
    let wanted = wanted.to_string();
    type_names(board)
        .iter()
        .any(|value| value.to_string() == wanted)
}

fn type_names(board: &NSPasteboard) -> Vec<Retained<NSString>> {
    board
        .types()
        .map(|types| types.to_vec())
        .unwrap_or_default()
}

fn has_request_marker(board: &NSPasteboard) -> bool {
    type_names(board)
        .iter()
        .any(|value| value.to_string() == REQUEST_MARKER_TYPE)
}

/// Privacy / exclusion markers (§1.1). Matching is a lower-cased substring test.
const HARD_SECRET_MARKERS: [&str; 6] = [
    "concealed",
    "transient",
    "excludeclipboardcontentfrommonitorprocessing",
    "org.nspasteboard.promised",
    "onepassword",
    "autogenerated",
];

fn is_private(board: &NSPasteboard) -> bool {
    let types = type_names(board);
    let lowered: Vec<String> = types
        .iter()
        .map(|value| value.to_string().to_lowercase())
        .collect();

    if lowered.iter().any(|name| {
        HARD_SECRET_MARKERS
            .iter()
            .any(|marker| name.contains(marker))
    }) {
        return true;
    }

    // Windows style "may be included in history" flag: private unless any byte
    // of that representation is non-zero.
    for (index, name) in lowered.iter().enumerate() {
        if !name.contains("canincludeinclipboardhistory") {
            continue;
        }
        let allowed = types
            .get(index)
            .and_then(|value| board.dataForType(value))
            .map(|data| data.to_vec().iter().any(|byte| *byte != 0))
            .unwrap_or(false);
        if !allowed {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_markers_cover_the_documented_set() {
        for marker in [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
            "com.agilebits.onepassword",
            "org.nspasteboard.AutoGeneratedType",
            "org.nspasteboard.promised",
            "ExcludeClipboardContentFromMonitorProcessing",
        ] {
            let lower = marker.to_lowercase();
            assert!(
                HARD_SECRET_MARKERS
                    .iter()
                    .any(|candidate| lower.contains(candidate)),
                "marker {marker} should be treated as private"
            );
        }
        let plain = "public.utf8-plain-text";
        assert!(!HARD_SECRET_MARKERS
            .iter()
            .any(|candidate| plain.contains(candidate)));
    }
}
