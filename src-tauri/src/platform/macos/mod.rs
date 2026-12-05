//! macOS platform layer: NSPasteboard, CGEventTap, NSWorkspace, Cmd+V and the
//! LaunchAgent used for "launch at login".
//!
//! The rest of the app only sees the functions re-exported from
//! [`crate::platform`], whose signatures are defined by `platform/unsupported.rs`.
//!
//! Unsafe policy: every call into AppKit / CoreGraphics / ApplicationServices
//! lives in one of these modules, inside the smallest possible `unsafe` block,
//! with a comment stating the invariant that makes the call sound.
//!
//! Behavioural source of truth: `docs/tauri/backend-spec.md` §1.1 (macOS
//! capture), §2.1/§2.2 (hotkey syntax and double tap state machine), §4.2
//! (foreground target), §5.1 (paste), §9.1 (LaunchAgent) and §11 (Chinese
//! user-facing strings).

mod autostart;
mod carbon;
mod clipboard;
mod hotkey;
mod imageio;
mod paste;
mod permissions;
mod target;

pub use autostart::set_launch_at_login;
pub use clipboard::{read_text, start_clipboard_monitor, verify_payload, write_payload};
pub use hotkey::{hotkey_service_running, start_hotkey_service, update_hotkey};
pub use paste::send_paste;
pub use permissions::{
    accessibility_trusted, open_accessibility_settings, request_accessibility_prompt,
    reset_accessibility_authorization,
};
pub use target::{activate_target, capture_target, target_is_valid};

use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Pasteboard type carrying our request id; it is what makes a self write
/// recognisable after the fact (§1.1 "自身写入 marker 如何排除").
pub(crate) const REQUEST_MARKER_TYPE: &str = "application/x-clipsoon-request-id";

/// `NSPasteboard.changeCount()` poll interval (§1.1, 220 ms).
pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(220);

/// Delay before reading a freshly changed pasteboard so the writer can release
/// its lock (`_CLIPBOARD_SETTLE_MS = 70`).
pub(crate) const SETTLE_DELAY: Duration = Duration::from_millis(70);

/// Retry back-off after a failed read (`_CLIPBOARD_RETRY_DELAYS_MS = (90, 180)`),
/// i.e. three attempts in total.
pub(crate) const RETRY_DELAYS: [Duration; 2] =
    [Duration::from_millis(90), Duration::from_millis(180)];

/// Text clips larger than this are dropped instead of being stored.
pub(crate) const MAX_TEXT_BYTES: usize = 8 * 1024 * 1024;

/// Upper bound for a single image representation (mirrors the 256 MiB Windows cap).
pub(crate) const MAX_IMAGE_BYTES: usize = 256 * 1024 * 1024;

/// Default double tap interval (`DEFAULT_DOUBLE_TAP_MS = 420`, allowed 180..900).
pub(crate) const DEFAULT_DOUBLE_TAP_MS: i64 = 420;

/// Poisons are ignored on purpose: a panicking clipboard/hotkey ticket must not
/// take the whole process down or permanently disable the service.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Run `body` with an active autorelease pool. Called on the clipboard poll
/// thread and inside the event tap callback, both of which are plain Rust
/// threads without an AppKit-provided pool.
pub(crate) fn with_autorelease_pool<R>(body: impl FnOnce() -> R) -> R {
    objc2::rc::autoreleasepool(|_pool| body())
}

/// Monotonic seconds used by the double tap state machine (`time.monotonic`).
pub(crate) fn monotonic_seconds() -> f64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// macOS has no plain-text compatibility pass: the system already writes Excel
/// selections as tab separated `public.utf8-plain-text` (spec §1.1).
pub fn set_plain_text_compat(_enabled: bool, _targets: Vec<String>) {}
