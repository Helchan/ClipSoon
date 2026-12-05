//! Fallback implementation for platforms without a native integration.
//!
//! This module is also the **signature reference** for the macOS and Windows
//! implementations: every function below must be provided with the same name and
//! type by `platform/macos.rs` and `platform/windows.rs`.

use super::{
    ClipSink, HotkeyConfig, HotkeySink, MonitorControl, Payload, TargetSnapshot, WriteReceipt,
};
use std::path::Path;
use std::sync::Arc;

pub fn start_clipboard_monitor(
    _sink: ClipSink,
    _control: Arc<MonitorControl>,
) -> Result<(), String> {
    Err("当前平台不支持剪贴板采集".into())
}

pub fn write_payload(_payload: &Payload, _request_id: &str) -> Result<WriteReceipt, String> {
    Err("当前平台不支持写入剪贴板".into())
}

pub fn verify_payload(_receipt: &WriteReceipt) -> bool {
    false
}

pub fn read_text() -> Option<String> {
    None
}

pub fn start_hotkey_service(_config: HotkeyConfig, _sink: HotkeySink) -> Result<(), String> {
    Err("当前平台不支持全局快捷键".into())
}

pub fn update_hotkey(_config: HotkeyConfig) -> Result<(), String> {
    Err("当前平台不支持全局快捷键".into())
}

pub fn capture_target() -> Option<TargetSnapshot> {
    None
}

pub fn activate_target(_target: &TargetSnapshot) -> bool {
    false
}

pub fn target_is_valid(_target: &TargetSnapshot) -> bool {
    false
}

pub fn send_paste() -> Result<bool, String> {
    Err("当前平台不支持自动粘贴".into())
}

pub fn accessibility_trusted() -> bool {
    false
}

pub fn hotkey_service_running() -> bool {
    false
}

pub fn set_launch_at_login(_enabled: bool, _app_path: &Path) -> Result<(), String> {
    Err("当前平台不支持开机自启".into())
}

pub fn set_plain_text_compat(_enabled: bool, _targets: Vec<String>) {}
