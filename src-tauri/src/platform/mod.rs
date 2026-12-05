//! Platform abstraction: clipboard, global hotkey, foreground target and paste.
//!
//! Each platform implements the free functions re-exported here. The rest of
//! the app is platform agnostic and only sees these signatures.
//!
//! Convention: functions never panic and return Chinese error strings that can
//! be shown to the user verbatim.

use crate::model::ClipKind;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// A clipboard payload read from the OS clipboard / pasteboard.
#[derive(Clone, Debug)]
pub struct Captured {
    pub kind: ClipKind,
    pub text: String,
    pub files: Vec<String>,
    /// Lossless PNG bytes for image captures.
    pub png: Vec<u8>,
    pub width: i64,
    pub height: i64,
}

impl Captured {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            kind: ClipKind::Text,
            text: text.into(),
            files: Vec::new(),
            png: Vec::new(),
            width: 0,
            height: 0,
        }
    }

    pub fn files(files: Vec<String>) -> Self {
        Self {
            kind: ClipKind::Files,
            text: String::new(),
            files,
            png: Vec::new(),
            width: 0,
            height: 0,
        }
    }

    pub fn image(png: Vec<u8>, width: i64, height: i64) -> Self {
        Self {
            kind: ClipKind::Image,
            text: String::new(),
            files: Vec::new(),
            png,
            width,
            height,
        }
    }
}

/// Payload requested by the app when it writes to the clipboard.
#[derive(Clone, Debug)]
pub enum Payload {
    Text(String),
    Files(Vec<String>),
    Image {
        png: Vec<u8>,
        width: i64,
        height: i64,
    },
}

impl Payload {
    pub fn kind(&self) -> ClipKind {
        match self {
            Payload::Text(_) => ClipKind::Text,
            Payload::Files(_) => ClipKind::Files,
            Payload::Image { .. } => ClipKind::Image,
        }
    }
}

/// Receipt of a confirmed clipboard write.
#[derive(Clone, Debug)]
pub struct WriteReceipt {
    pub request_id: String,
    pub sequence: Option<i64>,
}

/// Foreground app/window captured when the panel was invoked.
#[derive(Clone, Debug, Default)]
pub struct TargetSnapshot {
    pub pid: u32,
    pub app_name: String,
    /// Windows top-level HWND (0 on macOS).
    pub window: u64,
    /// Windows top-level window GUI thread id.
    pub thread: u32,
    /// Windows HWND that actually owns keyboard focus (0 on macOS).
    pub focus_window: u64,
    pub focus_thread: u32,
    pub focus_pid: u32,
}

impl TargetSnapshot {
    pub fn is_empty(&self) -> bool {
        self.pid == 0 && self.window == 0
    }
}

pub type ClipSink = Arc<dyn Fn(Captured) + Send + Sync>;
pub type HotkeySink = Arc<dyn Fn(TargetSnapshot) + Send + Sync>;

/// Shared monitor state that the app can flip without restarting the monitor.
#[derive(Default)]
pub struct MonitorControl {
    /// When true the monitor must not emit captures (setting `capture_enabled`).
    pub paused: AtomicBool,
    /// Clipboard sequence of our own write, to be ignored by the monitor.
    pub ignored_sequence: std::sync::atomic::AtomicI64,
}

impl MonitorControl {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused
            .store(paused, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn ignore_sequence(&self, sequence: Option<i64>) {
        self.ignored_sequence
            .store(sequence.unwrap_or(-1), std::sync::atomic::Ordering::Relaxed);
    }

    /// Returns true (and clears the marker) when this sequence is our own write.
    pub fn take_ignored(&self, sequence: i64) -> bool {
        if self
            .ignored_sequence
            .load(std::sync::atomic::Ordering::Relaxed)
            == sequence
        {
            self.ignored_sequence
                .store(-1, std::sync::atomic::Ordering::Relaxed);
            return true;
        }
        false
    }
}

/// Global hotkey configuration value, e.g. `double:ctrl` or `combo:ctrl+shift+space`.
#[derive(Clone, Debug)]
pub struct HotkeyConfig {
    pub value: String,
    pub double_tap_interval_ms: i64,
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(not(any(target_os = "macos", windows)))]
mod unsupported;
#[cfg(not(any(target_os = "macos", windows)))]
pub use unsupported::*;

/// Application handle captured at startup, used by platform code that must run
/// work on the main thread (Carbon hotkeys, AppKit calls).
static APP_HANDLE: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

pub fn set_app_handle(app: tauri::AppHandle) {
    let _ = APP_HANDLE.set(app);
}

pub(crate) fn app_handle() -> Option<&'static tauri::AppHandle> {
    APP_HANDLE.get()
}

/// Stable platform identifier used by the frontend to pick metrics.
pub fn platform_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

/// Open a path in Finder / Explorer.
pub fn reveal_path(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("无法打开目录：{error}"))
    }
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("无法打开目录：{error}"))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("无法打开目录：{error}"))
    }
}
