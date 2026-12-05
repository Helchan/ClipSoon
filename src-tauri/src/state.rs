//! Shared application state and settings side effects.

use crate::model::{ClipItem, HistoryFilter};
use crate::platform::{self, HotkeyConfig, MonitorControl, TargetSnapshot};
use crate::repo::HistoryRepository;
use crate::search::SearchEngine;
use crate::settings::{self, AppSettings, SettingsPatch, SettingsStore};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ViewerPayload {
    pub item_id: String,
    pub title: String,
    pub image_path: String,
    pub width: i64,
    pub height: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct StatusEvent {
    pub message: String,
    pub kind: &'static str,
    pub timeout_ms: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Bootstrap {
    pub items: Vec<ClipItem>,
    pub settings: AppSettings,
    pub version: String,
    pub platform: String,
    pub hotkey_label: String,
    pub accessibility_trusted: bool,
    pub data_dir: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct SettingsSnapshot {
    pub settings: AppSettings,
    pub version: String,
    pub platform: String,
    pub hotkey_label: String,
    pub accessibility_trusted: bool,
    pub data_dir: String,
    pub hotkey_supported: bool,
    /// Whether the global hotkey listener is actually installed right now.
    pub hotkey_active: bool,
}

pub struct AppState {
    pub app: AppHandle,
    pub data_dir: PathBuf,
    pub settings: SettingsStore,
    pub repo: Arc<HistoryRepository>,
    pub index: RwLock<SearchEngine>,
    pub monitor: Arc<MonitorControl>,
    pub target: Mutex<Option<TargetSnapshot>>,
    pub viewer: Mutex<Option<ViewerPayload>>,
    pub sending: AtomicBool,
    pub settings_open: AtomicBool,
    pub accessibility_handoff: AtomicBool,
    pub panel_open: AtomicBool,
    /// While set, focus loss must not hide the panel (viewer/settings handover).
    pub hide_suppressed_until: Mutex<Option<std::time::Instant>>,
}

impl AppState {
    pub fn new(app: AppHandle, data_dir: PathBuf) -> Result<Self, String> {
        let settings = SettingsStore::load(data_dir.join("settings.json"));
        let repo = Arc::new(HistoryRepository::new(data_dir.clone())?);
        let items = repo.list_items(None)?;
        let index = SearchEngine::new(&items);
        Ok(Self {
            app,
            data_dir,
            settings,
            repo,
            index: RwLock::new(index),
            monitor: MonitorControl::new(),
            target: Mutex::new(None),
            viewer: Mutex::new(None),
            sending: AtomicBool::new(false),
            settings_open: AtomicBool::new(false),
            accessibility_handoff: AtomicBool::new(false),
            panel_open: AtomicBool::new(false),
            hide_suppressed_until: Mutex::new(None),
        })
    }

    pub fn settings(&self) -> AppSettings {
        self.settings.get()
    }

    pub fn reload_index(&self) {
        if let Ok(items) = self.repo.list_items(None) {
            let mut index = self
                .index
                .write()
                .unwrap_or_else(|poison| poison.into_inner());
            index.replace(&items);
        }
    }

    /// Reload the in-memory index and tell the frontend the history changed.
    pub fn notify_clips_changed(&self) {
        self.reload_index();
        let _ = self.app.emit("clips-changed", ());
    }

    /// Records a successful use and lifts a single buried item to the front.
    ///
    /// A single-item use outside the first [`repo::USE_PROMOTION_WINDOW`] rows
    /// joins the front, so the next visit does not require scrolling. Batches
    /// keep their order, and a failed promotion never fails the copy: the
    /// payload is already on the clipboard.
    pub fn note_used(&self, ids: &[String], promote: bool) -> Result<(), String> {
        let result = self.repo.mark_used_many(ids);
        if result.is_ok() && promote && ids.len() == 1 {
            let _ = self
                .repo
                .promote_if_outside_window(&ids[0], crate::repo::USE_PROMOTION_WINDOW);
        }
        self.notify_clips_changed();
        result
    }

    pub fn search(
        &self,
        query: &str,
        filter: HistoryFilter,
        limit: Option<usize>,
    ) -> Vec<ClipItem> {
        let index = self
            .index
            .read()
            .unwrap_or_else(|poison| poison.into_inner());
        index
            .rank(query, filter, limit)
            .into_iter()
            .map(|result| result.item)
            .collect()
    }

    pub fn status(&self, message: impl Into<String>, kind: &'static str) {
        let _ = self.app.emit(
            "status",
            StatusEvent {
                message: message.into(),
                kind,
                timeout_ms: 4_000,
            },
        );
    }

    pub fn error(&self, message: impl Into<String>) {
        self.status(message, "error");
    }

    pub fn bootstrap(&self) -> Bootstrap {
        let settings = self.settings();
        Bootstrap {
            items: self.repo.list_items(None).unwrap_or_default(),
            settings: settings.clone(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            platform: platform::platform_name().to_string(),
            hotkey_label: settings.hotkey_label(),
            accessibility_trusted: platform::accessibility_trusted(),
            data_dir: self.data_dir.to_string_lossy().to_string(),
        }
    }

    pub fn settings_snapshot(&self) -> SettingsSnapshot {
        let settings = self.settings();
        SettingsSnapshot {
            settings: settings.clone(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            platform: platform::platform_name().to_string(),
            hotkey_label: settings.hotkey_label(),
            accessibility_trusted: platform::accessibility_trusted(),
            data_dir: self.data_dir.to_string_lossy().to_string(),
            hotkey_supported: !cfg!(target_os = "macos"),
            hotkey_active: platform::hotkey_service_running(),
        }
    }

    /// Persist a partial update and apply every side effect it implies.
    pub fn apply_settings(&self, mut patch: SettingsPatch) -> Result<AppSettings, String> {
        let previous = self.settings();
        if let Some(hotkey) = patch.hotkey.as_deref() {
            let normalized = migrate_hotkey(hotkey);
            if normalized != hotkey {
                self.status(
                    "Windows 已停用不可靠的双修饰键监听，当前使用 Ctrl+Shift+Space；可在设置中修改组合键。",
                    "info",
                );
            }
            if !settings::valid_hotkey(&normalized) {
                return Err("组合键必须包含 Ctrl/Shift/Alt/Command 和一个普通键。".into());
            }
            patch.hotkey = Some(normalized);
        }
        let mut next = self.settings();
        apply_patch(&mut next, patch);
        next = next.validated();
        self.commit_settings(previous, next)
    }

    pub fn reset_settings(&self) -> Result<AppSettings, String> {
        let previous = self.settings();
        let next = AppSettings::default().validated();
        self.commit_settings(previous, next)
    }

    fn commit_settings(
        &self,
        previous: AppSettings,
        next: AppSettings,
    ) -> Result<AppSettings, String> {
        let saved = match self.settings.save(&next) {
            Ok(saved) => saved,
            Err(error) => {
                let _ = self.app.emit("settings-changed", &previous);
                return Err(error);
            }
        };

        if previous.hotkey != saved.hotkey
            || previous.double_tap_interval_ms != saved.double_tap_interval_ms
        {
            let config = HotkeyConfig {
                value: saved.hotkey.clone(),
                double_tap_interval_ms: saved.double_tap_interval_ms,
            };
            if let Err(error) = platform::update_hotkey(config.clone()) {
                // Roll back to the last confirmed configuration.
                let reverted = AppSettings {
                    hotkey: previous.hotkey.clone(),
                    double_tap_interval_ms: previous.double_tap_interval_ms,
                    ..saved.clone()
                };
                let mut message = format!("{error}；已恢复上一个快捷键");
                if let Err(save_error) = self.settings.save(&reverted) {
                    message.push_str(&format!("；但无法保存恢复结果：{save_error}"));
                }
                let _ = platform::update_hotkey(HotkeyConfig {
                    value: reverted.hotkey,
                    double_tap_interval_ms: reverted.double_tap_interval_ms,
                });
                let current = self.settings.get();
                let _ = self.app.emit("settings-changed", &current);
                return Err(message);
            }
        }

        if previous.capture_enabled != saved.capture_enabled {
            self.monitor.set_paused(!saved.capture_enabled);
            let _ = self.app.emit("capture-state", saved.capture_enabled);
            self.status(
                if saved.capture_enabled {
                    "正在记录"
                } else {
                    "已暂停记录"
                },
                "info",
            );
        }

        if previous.launch_at_login != saved.launch_at_login {
            let executable = std::env::current_exe().unwrap_or_default();
            match platform::set_launch_at_login(saved.launch_at_login, &executable) {
                Ok(()) => self.status(
                    if saved.launch_at_login {
                        "已开启开机自启动"
                    } else {
                        "已关闭开机自启动"
                    },
                    "info",
                ),
                Err(error) => {
                    crate::logging::error(format_args!("launch at login failed: {error}"));
                    self.error(error);
                }
            }
        }

        if previous.plain_text_compat_enabled != saved.plain_text_compat_enabled
            || previous.plain_text_target_apps != saved.plain_text_target_apps
        {
            platform::set_plain_text_compat(
                saved.plain_text_compat_enabled,
                saved.plain_text_target_apps.clone(),
            );
        }

        if previous.max_history_items != saved.max_history_items
            || previous.retention_days != saved.retention_days
        {
            if let Ok(removed) = self
                .repo
                .cleanup(saved.max_history_items, saved.retention_days)
            {
                if removed > 0 {
                    self.notify_clips_changed();
                }
            }
        }

        let _ = self.app.emit("settings-changed", &saved);
        Ok(saved)
    }

    /// Keep the panel visible across a focus handover (viewer/settings close).
    pub fn suppress_hide_for(&self, duration: std::time::Duration) {
        let mut slot = self
            .hide_suppressed_until
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *slot = Some(std::time::Instant::now() + duration);
    }

    pub fn hide_suppressed(&self) -> bool {
        let mut slot = self
            .hide_suppressed_until
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        match *slot {
            Some(until) if std::time::Instant::now() < until => true,
            Some(_) => {
                *slot = None;
                false
            }
            None => false,
        }
    }

    pub fn panel(&self) -> Option<tauri::WebviewWindow> {
        self.app.get_webview_window("panel")
    }

    pub fn is_panel_visible(&self) -> bool {
        self.panel()
            .and_then(|window| window.is_visible().ok())
            .unwrap_or(false)
    }

    pub fn take_target(&self) -> Option<TargetSnapshot> {
        self.target
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    pub fn store_target(&self, target: Option<TargetSnapshot>) {
        let mut slot = self
            .target
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *slot = target.filter(|snapshot| !snapshot.is_empty());
    }
}

/// Windows cannot register a double-modifier hotkey; migrate it to the default.
fn migrate_hotkey(value: &str) -> String {
    if cfg!(windows) && value.starts_with("double:") {
        return settings::WINDOWS_DEFAULT_HOTKEY.to_string();
    }
    value.to_string()
}

fn apply_patch(target: &mut AppSettings, patch: SettingsPatch) {
    macro_rules! set {
        ($($field:ident),* $(,)?) => {
            $(if let Some(value) = patch.$field { target.$field = value; })*
        };
    }
    set!(
        hotkey,
        double_tap_interval_ms,
        max_history_items,
        retention_days,
        paste_delay_ms,
        image_batch_interval_ms,
        paste_after_selection,
        hide_on_deactivate,
        capture_enabled,
        remember_selection,
        selection_memory_seconds,
        launch_at_login,
        theme,
        plain_text_compat_enabled
    );
    if let Some(value) = patch.panel_x {
        target.panel_x = Some(value);
    }
    if let Some(value) = patch.panel_y {
        target.panel_y = Some(value);
    }
    if let Some(value) = patch.plain_text_target_apps {
        target.plain_text_target_apps = value;
    }
}

/// Whether the panel should currently keep itself open regardless of focus.
pub fn interaction_locked(state: &AppState) -> bool {
    state.settings_open.load(Ordering::Relaxed) || state.sending.load(Ordering::Relaxed)
}
