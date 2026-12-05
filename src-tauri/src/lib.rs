//! ClipSoon library: clipboard history model, storage, search and platform glue.

pub mod commands;
pub mod imageutil;
pub mod logging;
pub mod model;
pub mod panel;
pub mod platform;
pub mod repo;
pub mod search;
pub mod sender;
pub mod settings;
pub mod state;
pub mod tray;

use crate::model::{now_seconds, ClipKind};
use crate::platform::ClipSink;
use crate::state::AppState;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

fn data_dir() -> PathBuf {
    if let Ok(override_path) = std::env::var("CLIPSOON_DATA_DIR") {
        if !override_path.is_empty() {
            return PathBuf::from(override_path);
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    #[cfg(target_os = "macos")]
    {
        home.join("Library/Application Support/ClipSoon")
    }
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.clone())
            .join("ClipSoon")
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"))
            .join("ClipSoon")
    }
}

fn start_clipboard_monitor(state: Arc<AppState>) -> Result<(), String> {
    logging::info("starting clipboard monitor");
    let sink_state = state.clone();
    let sink: ClipSink = Arc::new(move |captured| {
        let result = match captured.kind {
            ClipKind::Text => sink_state
                .repo
                .add_text(&captured.text, &current_source_app()),
            ClipKind::Files => sink_state
                .repo
                .add_files(&captured.files, &current_source_app()),
            ClipKind::Image => sink_state.repo.add_image(
                &captured.png,
                captured.width,
                captured.height,
                &current_source_app(),
            ),
        };
        match result {
            Ok(item) => {
                logging::info(format_args!("captured {} clip: {}", item.kind, item.title));
                sink_state.notify_clips_changed();
                sink_state.status(format!("已记录：{}", item.title), "info");
            }
            Err(error) => {
                logging::error(format_args!("clipboard capture failed: {error}"));
                sink_state.error(format!("剪贴板记录失败：{error}"))
            }
        }
    });
    let control = state.monitor.clone();
    crate::platform::start_clipboard_monitor(sink, control)
}

/// Best-effort foreground app name used as `source_app` for new clips.
fn current_source_app() -> String {
    crate::platform::capture_target()
        .map(|target| target.app_name)
        .unwrap_or_default()
}

fn start_hotkey_service(state: Arc<AppState>) {
    let hotkey_state = state.clone();
    let sink: crate::platform::HotkeySink = Arc::new(move |target| {
        hotkey_state.store_target(Some(target));
        if hotkey_state.panel_open.load(Ordering::Relaxed) {
            crate::panel::hide(&hotkey_state);
        } else {
            let _ = crate::panel::show(&hotkey_state);
        }
    });
    let settings = state.settings();
    let config = crate::platform::HotkeyConfig {
        value: settings.hotkey.clone(),
        double_tap_interval_ms: settings.double_tap_interval_ms,
    };
    match crate::platform::start_hotkey_service(config, sink) {
        Ok(()) => logging::info("hotkey service started"),
        Err(error) => {
            logging::error(format_args!("hotkey service failed: {error}"));
            state.error(format!("全局快捷键不可用：{error}"));
        }
    }
}

fn start_file_history_sweep(state: Arc<AppState>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(3_000));
        if let Ok(removed) = state.repo.prune_missing_file_items(None) {
            if !removed.is_empty() {
                state.notify_clips_changed();
                state.status(
                    format!("已移除 {} 条源文件不存在的记录", removed.len()),
                    "info",
                );
            }
        }
        if let Ok(size) = state.repo.cleanup(
            state.settings().max_history_items,
            state.settings().retention_days,
        ) {
            if size > 0 {
                state.notify_clips_changed();
            }
        }
    });
}

fn install_window_handlers(app: &AppHandle, state: Arc<AppState>) {
    let panel_state = state.clone();
    if let Some(window) = app.get_webview_window("panel") {
        let state = panel_state.clone();
        window.on_window_event(move |event| match event {
            WindowEvent::Focused(focused) => {
                if *focused {
                    return;
                }
                crate::logging::info(format_args!(
                    "panel lost focus: hide_on_deactivate={} suppressed={} settings_open={} sending={}",
                    state.settings().hide_on_deactivate,
                    state.hide_suppressed(),
                    state.settings_open.load(Ordering::Relaxed),
                    state.sending.load(Ordering::Relaxed)
                ));
                if !state.settings().hide_on_deactivate {
                    return;
                }
                if state.hide_suppressed() {
                    return;
                }
                if state.settings_open.load(Ordering::Relaxed)
                    || state.sending.load(Ordering::Relaxed)
                {
                    return;
                }
                if let Some(viewer) = state.app.get_webview_window("viewer") {
                    if viewer.is_visible().unwrap_or(false) {
                        return;
                    }
                }
                crate::panel::hide(&state);
            }
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                crate::panel::hide(&state);
            }
            _ => {}
        });
    }

    let settings_state = state.clone();
    if let Some(window) = app.get_webview_window("settings") {
        let state = settings_state;
        window.on_window_event(move |event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                crate::panel::close_settings(&state);
            }
            WindowEvent::Focused(true) => {
                crate::panel::finish_accessibility_handoff(&state);
            }
            WindowEvent::Focused(false) if !state.accessibility_handoff.load(Ordering::Relaxed) => {
                crate::panel::close_settings(&state);
            }
            _ => {}
        });
    }

    let viewer_state = state;
    if let Some(window) = app.get_webview_window("viewer") {
        let state = viewer_state;
        window.on_window_event(move |event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                crate::panel::close_viewer(&state);
            }
            WindowEvent::Focused(false) => {
                crate::panel::close_viewer(&state);
            }
            _ => {}
        });
    }
}

fn apply_startup_settings(state: &Arc<AppState>) {
    let mut settings = state.settings();
    // Windows cannot register a double-modifier hotkey; migrate once and persist.
    if cfg!(windows) && settings.hotkey.starts_with("double:") {
        settings.hotkey = crate::settings::WINDOWS_DEFAULT_HOTKEY.to_string();
        if state.settings.save(&settings).is_ok() {
            state.status(
                "Windows 呼出快捷键已更新为 Ctrl+Shift+Space；可在设置中修改为其他组合键。",
                "info",
            );
        }
    }
    state.monitor.set_paused(!settings.capture_enabled);
    logging::info(format_args!(
        "accessibility trusted: {}, hotkey: {}, theme: {}",
        crate::platform::accessibility_trusted(),
        settings.hotkey,
        settings.theme
    ));
    if settings.launch_at_login {
        let executable = std::env::current_exe().unwrap_or_default();
        if crate::platform::set_launch_at_login(true, &executable).is_err() {
            state.error("无法更新开机自启动");
        }
    }
    if let Ok(removed) = state
        .repo
        .cleanup(settings.max_history_items, settings.retention_days)
    {
        if removed > 0 {
            state.notify_clips_changed();
        }
    }
    crate::platform::set_plain_text_compat(
        settings.plain_text_compat_enabled,
        settings.plain_text_target_apps.clone(),
    );
    let _ = now_seconds();
}

pub fn run() {
    let directory = data_dir();
    let _ = std::fs::create_dir_all(&directory);
    logging::init(&directory);
    logging::info("process started");

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            logging::info("second instance detected; showing panel");
            let state = app.state::<Arc<AppState>>().inner().clone();
            state.store_target(crate::platform::capture_target());
            match crate::panel::show(&state) {
                Ok(()) => logging::info("panel shown from second instance"),
                Err(error) => logging::error(format_args!("panel show failed: {error}")),
            }
        }))
        .setup(move |app| {
            let handle = app.handle().clone();
            #[cfg(target_os = "macos")]
            {
                let _ = handle.set_activation_policy(tauri::ActivationPolicy::Accessory);
            }
            logging::info(format_args!(
                "ClipSoon {} starting, data dir {}, exe {}",
                env!("CARGO_PKG_VERSION"),
                directory.display(),
                std::env::current_exe()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default()
            ));
            crate::platform::set_app_handle(handle.clone());
            let state = Arc::new(AppState::new(handle.clone(), directory.clone())?);
            app.manage(state.clone());

            apply_startup_settings(&state);
            install_window_handlers(&handle, state.clone());
            if let Err(error) = start_clipboard_monitor(state.clone()) {
                logging::error(format_args!("clipboard monitor failed: {error}"));
                state.error(format!("剪贴板监视不可用：{error}"));
            }
            start_hotkey_service(state.clone());
            start_file_history_sweep(state.clone());
            if let Err(error) = crate::tray::build(&handle) {
                state.error(format!("系统托盘不可用：{error}"));
            }
            // Development / smoke-test hook: `--show-panel` opens the panel once
            // the webviews are ready, which the global hotkey cannot do in CI.
            if std::env::args().any(|argument| argument == "--show-panel") {
                let panel_state = state.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(900));
                    panel_state.store_target(crate::platform::capture_target());
                    match crate::panel::show(&panel_state) {
                        Ok(()) => logging::info("panel shown by --show-panel"),
                        Err(error) => logging::error(format_args!("panel show failed: {error}")),
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::list_clips,
            commands::search_clips,
            commands::set_favorite,
            commands::delete_clips,
            commands::clear_history,
            commands::send_clips,
            commands::hide_panel,
            commands::show_panel,
            commands::toggle_panel,
            commands::toggle_panel_with_target,
            commands::open_settings,
            commands::focus_settings_window,
            commands::close_settings,
            commands::settings_snapshot,
            commands::update_settings,
            commands::reset_settings,
            commands::open_data_dir,
            commands::request_accessibility,
            commands::recheck_accessibility,
            commands::restart_app,
            commands::image_thumbnail,
            commands::image_preview,
            commands::image_full,
            commands::preview_text_file,
            commands::open_image_viewer,
            commands::close_image_viewer,
            commands::viewer_payload,
            commands::set_panel_position,
            commands::panel_ready,
            commands::report_status,
            commands::log_probe,
        ])
        .build(tauri::generate_context!())
        .expect("ClipSoon 启动失败")
        .run(|app, event| {
            if let RunEvent::ExitRequested { api, code, .. } = event {
                // Hiding windows must not terminate the app; only the tray quit
                // path (code Some) is allowed to exit.
                if code.is_none() {
                    api.prevent_exit();
                }
            }
            let _ = app;
        });
}
