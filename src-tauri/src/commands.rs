//! Tauri commands exposed to the three webview windows.

use crate::model::{ClipItem, HistoryFilter};
use crate::panel;
use crate::platform;
use crate::sender::{self, SendOutcome};
use crate::settings::{AppSettings, SettingsPatch};
use crate::state::{AppState, Bootstrap, SettingsSnapshot, ViewerPayload};
use std::sync::Arc;
use tauri::{Manager, State};

type Shared<'a> = State<'a, Arc<AppState>>;

fn parse_filter(value: &str) -> HistoryFilter {
    match value {
        "favorites" => HistoryFilter::Favorites,
        "text" => HistoryFilter::Text,
        "image" => HistoryFilter::Image,
        "files" => HistoryFilter::Files,
        _ => HistoryFilter::All,
    }
}

#[tauri::command]
pub fn bootstrap(state: Shared<'_>) -> Bootstrap {
    state.bootstrap()
}

#[tauri::command]
pub fn list_clips(state: Shared<'_>, limit: Option<usize>) -> Result<Vec<ClipItem>, String> {
    state.repo.list_items(limit)
}

#[tauri::command]
pub fn search_clips(
    state: Shared<'_>,
    query: String,
    filter: String,
    limit: Option<usize>,
) -> Vec<ClipItem> {
    state.search(&query, parse_filter(&filter), limit)
}

#[tauri::command]
pub fn set_favorite(state: Shared<'_>, ids: Vec<String>, favorite: bool) -> Result<(), String> {
    state.repo.set_favorite_many(&ids, favorite)?;
    state.notify_clips_changed();
    let count = ids.len();
    state.status(
        if favorite {
            format!("已收藏 {count} 条")
        } else {
            format!("已取消收藏 {count} 条")
        },
        "success",
    );
    Ok(())
}

#[tauri::command]
pub fn delete_clips(state: Shared<'_>, ids: Vec<String>) -> Result<(), String> {
    let deleted = state.repo.delete_many(&ids)?;
    state.notify_clips_changed();
    state.status(format!("已删除 {deleted} 条"), "success");
    Ok(())
}

#[tauri::command]
pub fn clear_history(state: Shared<'_>, scope: String) -> Result<usize, String> {
    let (removed, label) = match scope.as_str() {
        "favorites" => (state.repo.clear_favorites()?, "收藏"),
        "non_favorites" => (state.repo.clear_non_favorites()?, "非收藏"),
        "text" => (state.repo.clear_kind(crate::model::ClipKind::Text)?, "文本"),
        "image" => (
            state.repo.clear_kind(crate::model::ClipKind::Image)?,
            "截图",
        ),
        "files" => (
            state.repo.clear_kind(crate::model::ClipKind::Files)?,
            "文件",
        ),
        _ => (state.repo.clear_all()?, "全部"),
    };
    state.notify_clips_changed();
    state.status(
        if label == "非收藏" {
            format!("已清空 {removed} 条非收藏历史")
        } else if label == "全部" {
            format!("已清空 {removed} 条历史")
        } else {
            format!("已清空 {removed} 条{label}历史")
        },
        "success",
    );
    Ok(removed)
}

#[tauri::command]
pub fn send_clips(state: Shared<'_>, ids: Vec<String>) -> SendOutcome {
    let outcome = sender::send(&state, &ids);
    if !outcome.success {
        state.error(outcome.message.clone());
    } else {
        state.status(outcome.message.clone(), "success");
    }
    outcome
}

#[tauri::command]
pub fn hide_panel(state: Shared<'_>) {
    if state
        .settings_open
        .load(std::sync::atomic::Ordering::Relaxed)
    {
        panel::close_settings(&state);
    }
    panel::hide(&state);
}

#[tauri::command]
pub fn show_panel(state: Shared<'_>) -> Result<(), String> {
    panel::show(&state)
}

#[tauri::command]
pub fn toggle_panel(state: Shared<'_>) {
    panel::toggle(&state);
}

#[tauri::command]
pub fn toggle_panel_with_target(state: Shared<'_>) {
    // Capturing the target before toggling mirrors the hotkey path.
    let target = platform::capture_target();
    state.store_target(target);
    panel::toggle(&state);
}

#[tauri::command]
pub fn open_settings(state: Shared<'_>) -> Result<(), String> {
    panel::show_settings(&state)
}

#[tauri::command]
pub fn close_settings(state: Shared<'_>) {
    panel::close_settings(&state);
}

#[tauri::command]
pub fn settings_snapshot(state: Shared<'_>) -> SettingsSnapshot {
    state.settings_snapshot()
}

#[tauri::command]
pub fn update_settings(state: Shared<'_>, patch: SettingsPatch) -> Result<AppSettings, String> {
    state.apply_settings(patch)
}

#[tauri::command]
pub fn reset_settings(state: Shared<'_>) -> Result<AppSettings, String> {
    state.reset_settings()
}

#[tauri::command]
pub fn open_data_dir(state: Shared<'_>) -> Result<(), String> {
    platform::reveal_path(&state.data_dir).inspect_err(|_error| {
        state.error("无法打开数据目录");
    })
}

/// Make sure the settings window is the key window before recording a shortcut.
///
/// Borderless utility windows shown while the app is inactive may stay unfocused,
/// in which case the webview never receives keydown events.
#[tauri::command]
pub fn focus_settings_window(state: Shared<'_>) {
    if let Some(window) = state.app.get_webview_window("settings") {
        let _ = window.show();
        let _ = window.set_focus();
        crate::logging::info("settings window focused for hotkey recording");
    }
}

/// Returns true when ClipSoon is already trusted, otherwise opens System Settings.
#[tauri::command]
pub async fn request_accessibility(state: Shared<'_>, reset: bool) -> Result<bool, String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (state, reset);
        Ok(platform::accessibility_trusted())
    }

    #[cfg(target_os = "macos")]
    {
        use tauri::async_runtime::{channel, spawn_blocking};

        if platform::accessibility_trusted() {
            return Ok(true);
        }
        if reset {
            let bundle_id = state.app.config().identifier.clone();
            spawn_blocking(move || platform::reset_accessibility_authorization(&bundle_id))
                .await
                .map_err(|error| format!("无法重置辅助功能授权：{error}"))??;
        }

        let (sender, mut receiver) = channel(1);
        let window_state = Arc::clone(state.inner());
        state
            .app
            .run_on_main_thread(move || {
                if let Err(error) = panel::begin_accessibility_handoff(&window_state) {
                    let _ = sender.try_send(Err(error));
                    return;
                }
                if platform::request_accessibility_prompt() {
                    panel::finish_accessibility_handoff(&window_state);
                    let _ = sender.try_send(Ok(true));
                    return;
                }
                platform::open_accessibility_settings(move |result| {
                    let _ = sender.try_send(result.map(|()| false));
                });
            })
            .map_err(|error| format!("无法打开辅助功能设置：{error}"))?;

        let result = receiver
            .recv()
            .await
            .unwrap_or_else(|| Err("无法打开辅助功能设置".into()));
        if result.is_err() {
            let window_state = Arc::clone(state.inner());
            let _ = state
                .app
                .run_on_main_thread(move || panel::finish_accessibility_handoff(&window_state));
        }
        result
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct AccessibilityStatus {
    pub trusted: bool,
    pub restart_required: bool,
}

/// Read permission silently and retry a missing double-tap listener after a grant.
#[tauri::command]
pub fn recheck_accessibility(state: Shared<'_>) -> AccessibilityStatus {
    let trusted = platform::accessibility_trusted();
    let settings = state.settings();
    let needs_tap = cfg!(target_os = "macos") && settings.hotkey.starts_with("double:");
    if trusted && needs_tap && !platform::hotkey_service_running() {
        let _ = platform::update_hotkey(platform::HotkeyConfig {
            value: settings.hotkey,
            double_tap_interval_ms: settings.double_tap_interval_ms,
        });
    }
    AccessibilityStatus {
        trusted,
        restart_required: trusted && needs_tap && !platform::hotkey_service_running(),
    }
}

#[tauri::command]
pub fn restart_app(state: Shared<'_>) {
    crate::logging::info("restarting app at user request");
    state.app.restart();
}

/// Cached, downscaled image as a `data:` URL for the list thumbnails.
#[tauri::command]
pub fn image_thumbnail(state: Shared<'_>, id: String, target_px: u32) -> Option<String> {
    image_scaled_data(&state, &id, target_px, 512)
}

/// Cached, downscaled image as a `data:` URL for the preview pane.
#[tauri::command]
pub fn image_preview(state: Shared<'_>, id: String, max_edge: u32) -> Option<String> {
    image_scaled_data(&state, &id, max_edge, 2400)
}

fn image_scaled_data(state: &AppState, id: &str, edge: u32, cap: u32) -> Option<String> {
    let item = state.repo.get(id).ok().flatten()?;
    if item.kind != crate::model::ClipKind::Image {
        return None;
    }
    let source = std::path::PathBuf::from(&item.image_path);
    if !source.is_file() {
        return None;
    }
    let cache = state.data_dir.join("thumbnails");
    let edge = edge.clamp(16, cap);
    let path = crate::imageutil::scaled_png_for(&source, edge, &cache).ok()?;
    let bytes = std::fs::read(path).ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        crate::imageutil::base64_encode(&bytes)
    ))
}

/// Original PNG bytes for the image viewer (binary IPC response).
#[tauri::command]
pub fn image_full(state: Shared<'_>, id: String) -> Result<tauri::ipc::Response, String> {
    let item = state
        .repo
        .get(&id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "历史项不存在".to_string())?;
    if item.kind != crate::model::ClipKind::Image {
        return Err("该历史项不是图片".into());
    }
    let bytes =
        std::fs::read(&item.image_path).map_err(|error| format!("无法读取图片：{error}"))?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub fn preview_text_file(path: String, limit: usize) -> String {
    let limit = limit.clamp(1, 65_536);
    let Ok(bytes) = std::fs::read(&path) else {
        return String::new();
    };
    let slice = &bytes[..bytes.len().min(4_096)];
    let text = String::from_utf8_lossy(slice).to_string();
    text.chars().take(limit).collect()
}

#[tauri::command]
pub fn open_image_viewer(state: Shared<'_>, id: String) -> Result<(), String> {
    let Some(item) = state.repo.get(&id).map_err(|error| error.to_string())? else {
        return Err("历史项不存在".into());
    };
    panel::open_viewer(&state, &item)
}

#[tauri::command]
pub fn close_image_viewer(state: Shared<'_>) {
    panel::close_viewer(&state);
}

#[tauri::command]
pub fn viewer_payload(state: Shared<'_>) -> Option<ViewerPayload> {
    state
        .viewer
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

#[tauri::command]
pub fn set_panel_position(state: Shared<'_>, x: i64, y: i64) -> Result<(), String> {
    let current = state.settings();
    if current.panel_x == Some(x) && current.panel_y == Some(y) {
        return Ok(());
    }
    state.settings.update(SettingsPatch {
        panel_x: Some(x),
        panel_y: Some(y),
        ..SettingsPatch::default()
    })?;
    Ok(())
}

#[tauri::command]
pub fn panel_ready(state: Shared<'_>) {
    // The frontend signals first paint; ensure the panel is focused.
    if let Some(window) = state.panel() {
        let _ = window.set_focus();
    }
}

/// Diagnostics hook used by the smoke-test harness and the panel show path.
#[tauri::command]
pub fn log_probe(message: String) {
    crate::logging::info(format_args!("webview probe: {message}"));
}

#[tauri::command]
pub fn report_status(state: Shared<'_>, message: String, kind: String) {
    let kind: &'static str = match kind.as_str() {
        "error" => "error",
        "success" => "success",
        _ => "info",
    };
    state.status(message, kind);
}
