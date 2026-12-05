//! Windows platform layer for ClipSoon (Tauri 2 / Rust).
//!
//! Re-exports exactly the 14 functions declared by
//! `platform/unsupported.rs`, split into focused submodules:
//!
//! * [`clipboard`] – capture monitor, write / verify, plain text read
//! * [`hotkey`]    – `RegisterHotKey` host and hot-swapping
//! * [`target`]    – foreground snapshot / restore / validation
//! * [`paste`]     – `SendInput` Ctrl+V injection
//! * [`autostart`] – HKCU Run entry and accessibility no-ops
//! * [`plaintext`] – per-application plain text compatibility hook
//! * [`win32`]     – raw Win32 helpers (handles, memory, message windows)
//! * [`pure`]      – OS independent logic (parsing, layout, image conversion)

mod autostart;
mod clipboard;
mod hotkey;
mod paste;
mod plaintext;
mod pure;
mod target;
mod win32;

pub use autostart::{accessibility_trusted, set_launch_at_login};
pub use clipboard::{read_text, start_clipboard_monitor, verify_payload, write_payload};
pub use hotkey::{hotkey_service_running, start_hotkey_service, update_hotkey};
pub use paste::send_paste;
pub use plaintext::set_plain_text_compat;
pub use target::{activate_target, capture_target, target_is_valid};
