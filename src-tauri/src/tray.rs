//! System tray icon and menu (显示窗口 / 暂停记录 / 设置… / 退出).

use crate::panel;
use crate::platform;
use crate::state::AppState;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

pub struct TrayHandles {
    pub pause_item: CheckMenuItem<tauri::Wry>,
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "显示窗口", true, None::<&str>)?;
    let pause = CheckMenuItem::with_id(app, "pause", "暂停记录", true, false, None::<&str>)?;
    let settings_item = MenuItem::with_id(app, "settings", "设置…", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &pause, &settings_item, &separator, &quit])?;

    let state = app.state::<Arc<AppState>>().inner().clone();
    if !state.settings().capture_enabled {
        let _ = pause.set_checked(true);
    }
    app.manage(TrayHandles {
        pause_item: pause.clone(),
    });

    let mut builder = TrayIconBuilder::with_id("clipsoon-tray")
        .tooltip("ClipSoon")
        .menu(&menu)
        .show_menu_on_left_click(false);
    // macOS menu bar: a monochrome template image that the system recolours for
    // light/dark menu bars. Other platforms use the full-colour app icon.
    #[cfg(target_os = "macos")]
    {
        if let Ok(template) =
            tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))
        {
            builder = builder.icon_templated(template);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        if let Some(icon) = app.default_window_icon().cloned() {
            builder = builder.icon(icon);
        }
    }

    let menu_state = state.clone();
    builder = builder.on_menu_event(move |app, event| match event.id.as_ref() {
        "show" => {
            let state = app.state::<Arc<AppState>>().inner().clone();
            state.store_target(platform::capture_target());
            let _ = panel::show(&state);
        }
        "pause" => {
            let handles = app.state::<TrayHandles>();
            let paused = handles.pause_item.is_checked().unwrap_or(false);
            let _ = menu_state.apply_settings(crate::settings::SettingsPatch {
                capture_enabled: Some(!paused),
                ..Default::default()
            });
        }
        "settings" => {
            let state = app.state::<Arc<AppState>>().inner().clone();
            let _ = panel::show_settings(&state);
        }
        "quit" => {
            app.exit(0);
        }
        _ => {}
    });

    let tray_state = state.clone();
    builder = builder.on_tray_icon_event(move |tray, event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            let app = tray.app_handle();
            let state = app.state::<Arc<AppState>>().inner().clone();
            if state.panel_open.load(Ordering::Relaxed) {
                panel::hide(&state);
            } else {
                state.store_target(platform::capture_target());
                let _ = panel::show(&state);
            }
        }
    });
    let _ = tray_state;

    builder.build(app)?;
    Ok(())
}

/// Keep the tray checkbox in sync when capture state changes elsewhere.
pub fn sync_pause_item(app: &AppHandle, enabled: bool) {
    if let Some(handles) = app.try_state::<TrayHandles>() {
        let _ = handles.pause_item.set_checked(!enabled);
    }
}
