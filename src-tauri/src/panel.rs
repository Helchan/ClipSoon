//! Panel, settings and image viewer window choreography.

use crate::model::ClipItem;
use crate::state::{AppState, ViewerPayload};
use std::sync::atomic::Ordering;
use tauri::{Emitter, LogicalPosition, LogicalSize, Manager};

#[derive(Clone, Copy, Debug)]
struct PanelMetrics {
    min_width: f64,
    min_height: f64,
    max_width: f64,
    max_height: f64,
    width_ratio: f64,
    height_ratio: f64,
    settings_width: f64,
}

fn metrics() -> PanelMetrics {
    if cfg!(windows) {
        PanelMetrics {
            min_width: 620.0,
            min_height: 420.0,
            max_width: 840.0,
            max_height: 560.0,
            width_ratio: 0.60,
            height_ratio: 0.58,
            settings_width: 520.0,
        }
    } else {
        PanelMetrics {
            min_width: 720.0,
            min_height: 500.0,
            max_width: 920.0,
            max_height: 630.0,
            width_ratio: 0.68,
            height_ratio: 0.66,
            settings_width: 580.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Screen {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    scale: f64,
}

impl Screen {
    fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.left && x < self.left + self.width && y >= self.top && y < self.top + self.height
    }
}

fn screens(state: &AppState) -> Vec<Screen> {
    let mut out = Vec::new();
    if let Some(window) = state.panel() {
        if let Ok(monitors) = window.available_monitors() {
            for monitor in monitors {
                let scale = monitor.scale_factor();
                out.push(Screen {
                    left: monitor.position().x as f64 / scale,
                    top: monitor.position().y as f64 / scale,
                    width: monitor.size().width as f64 / scale,
                    height: monitor.size().height as f64 / scale,
                    scale,
                });
            }
        }
    }
    out
}

fn cursor_logical(state: &AppState) -> Option<(f64, f64, f64)> {
    let position = state.app.cursor_position().ok()?;
    let scale = screens(state)
        .into_iter()
        .find(|screen| screen.contains(position.x, position.y))
        .map(|screen| screen.scale)
        .unwrap_or(1.0);
    Some((position.x / scale, position.y / scale, scale))
}

/// Show the panel, recomputing size and position for the active screen.
pub fn show(state: &AppState) -> Result<(), String> {
    let Some(window) = state.panel() else {
        return Err("找不到主面板窗口".into());
    };
    let metrics = metrics();
    let settings = state.settings();
    let screens = screens(state);
    let cursor = cursor_logical(state);

    let mut screen = if let (Some(x), Some(y)) = (settings.panel_x, settings.panel_y) {
        screens
            .iter()
            .find(|screen| screen.contains(x as f64, y as f64))
    } else {
        None
    };
    if screen.is_none() {
        if let Some((x, y, _)) = cursor {
            screen = screens.iter().find(|screen| screen.contains(x, y));
        }
    }
    if screen.is_none() {
        screen = screens.first();
    }
    let (left, top, available_width, available_height) = match screen {
        Some(screen) => (screen.left, screen.top, screen.width, screen.height),
        None => (0.0, 0.0, 1440.0, 900.0),
    };

    let width = (available_width * metrics.width_ratio)
        .round()
        .clamp(metrics.min_width, metrics.max_width);
    let height = (available_height * metrics.height_ratio)
        .round()
        .clamp(metrics.min_height, metrics.max_height);

    let (x, y) = match (settings.panel_x, settings.panel_y) {
        (Some(x), Some(y)) => (x as f64, y as f64),
        _ => (
            left + (available_width - width) / 2.0,
            top + (available_height * 0.13).max(34.0),
        ),
    };
    let x = x.clamp(left, (left + available_width - width).max(left));
    let y = y.clamp(top, (top + available_height - height).max(top));

    let _ = window.set_size(LogicalSize::new(width, height));
    let _ = window.set_position(LogicalPosition::new(x, y));
    window
        .show()
        .map_err(|error| format!("无法显示面板：{error}"))?;
    let _ = window.set_focus();
    state
        .panel_open
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = state.app.emit("panel-shown", ());
    // Bring the webview keyboard focus back to the search field.
    let _ = window.eval("window.dispatchEvent(new Event('clipsoon-focus-search'))");
    let _ = window.eval(
        r#"try {
            const root = document.getElementById('root');
            const info = 'url=' + location.href
                + ' readyState=' + document.readyState
                + ' rootChildren=' + (root ? root.childElementCount : -1)
                + ' bodyBg=' + getComputedStyle(document.body).backgroundColor
                + ' shell=' + (document.querySelector('.frosted-shell') ? 'yes' : 'no');
            window.__TAURI_INTERNALS__.invoke('log_probe', { message: info }).catch(() => {});
        } catch (error) {
            window.__TAURI_INTERNALS__.invoke('log_probe', { message: 'error:' + error }).catch(() => {});
        }"#,
    );
    Ok(())
}

pub fn hide(state: &AppState) {
    crate::logging::info("hiding panel");
    state
        .panel_open
        .store(false, std::sync::atomic::Ordering::Relaxed);
    // Lets the panel snapshot type/search/selection for "记住上次状态".
    let _ = state.app.emit("panel-hidden", ());
    if let Some(window) = state.panel() {
        let _ = window.hide();
    }
}

pub fn toggle(state: &AppState) {
    if state.is_panel_visible() {
        hide(state);
    } else {
        let _ = show(state);
    }
}

pub fn show_settings(state: &AppState) -> Result<(), String> {
    let Some(window) = state.app.get_webview_window("settings") else {
        return Err("找不到设置窗口".into());
    };
    let metrics = metrics();
    let height = 650.0;
    let _ = window.set_size(LogicalSize::new(metrics.settings_width, height));
    if let Some(panel) = state.panel() {
        if let Ok(Some(monitor)) = panel.current_monitor() {
            let scale = monitor.scale_factor();
            let width = monitor.size().width as f64 / scale;
            let height_px = monitor.size().height as f64 / scale;
            let x = monitor.position().x as f64 / scale + (width - metrics.settings_width) / 2.0;
            let y = monitor.position().y as f64 / scale + (height_px - height) / 2.0;
            let _ = window.set_position(LogicalPosition::new(x.max(0.0), y.max(0.0)));
        }
    }
    state
        .settings_open
        .store(true, std::sync::atomic::Ordering::Relaxed);
    if let Some(panel) = state.panel() {
        let _ = panel.eval(
            "window.dispatchEvent(new CustomEvent('clipsoon-settings-open', { detail: { open: true } }))",
        );
    }
    window
        .show()
        .map_err(|error| format!("无法显示设置：{error}"))?;
    let _ = window.set_focus();
    Ok(())
}

pub fn close_settings(state: &AppState) {
    state
        .settings_open
        .store(false, std::sync::atomic::Ordering::Relaxed);
    state.suppress_hide_for(std::time::Duration::from_millis(400));
    if let Some(window) = state.app.get_webview_window("settings") {
        let _ = window.hide();
    }
    finish_accessibility_handoff(state);
    if let Some(panel) = state.panel() {
        let _ = panel.eval(
            "window.dispatchEvent(new CustomEvent('clipsoon-settings-open', { detail: { open: false } }))",
        );
        let _ = panel.set_focus();
        let _ = panel.eval("window.dispatchEvent(new Event('clipsoon-focus-search'))");
    }
}

#[cfg(target_os = "macos")]
pub fn begin_accessibility_handoff(state: &AppState) -> Result<(), String> {
    if !state.settings_open.load(Ordering::Relaxed) {
        return Err("ClipSoon 设置已关闭".into());
    }
    state.accessibility_handoff.store(true, Ordering::Relaxed);
    let windows = [state.panel(), state.app.get_webview_window("settings")];
    for window in windows.into_iter().flatten() {
        if let Err(error) = window.set_always_on_top(false) {
            finish_accessibility_handoff(state);
            return Err(format!("无法让系统设置显示在前面：{error}"));
        }
    }
    Ok(())
}

pub fn finish_accessibility_handoff(state: &AppState) {
    if state.accessibility_handoff.swap(false, Ordering::Relaxed) {
        let windows = [state.panel(), state.app.get_webview_window("settings")];
        for window in windows.into_iter().flatten() {
            let _ = window.set_always_on_top(true);
        }
    }
}

/// Open the frameless image viewer sized to the clipped image.
pub fn open_viewer(state: &AppState, item: &ClipItem) -> Result<(), String> {
    if item.kind != crate::model::ClipKind::Image || item.image_path.is_empty() {
        return Err("该历史项不是图片".into());
    }
    let Some(window) = state.app.get_webview_window("viewer") else {
        return Err("找不到图片查看器窗口".into());
    };
    let payload = ViewerPayload {
        item_id: item.id.clone(),
        title: item.title.clone(),
        image_path: item.image_path.clone(),
        width: item.width,
        height: item.height,
    };
    {
        let mut slot = state
            .viewer
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *slot = Some(payload.clone());
    }

    // Bound the window to the screen and keep a 96 px margin like the old viewer.
    let screens = screens(state);
    let cursor = cursor_logical(state);
    let screen = cursor
        .and_then(|(x, y, _)| screens.iter().find(|screen| screen.contains(x, y)).copied())
        .or_else(|| screens.first().copied());
    let (mut max_width, mut max_height, left, top) = match &screen {
        Some(screen) => (
            (screen.width - 96.0).max(180.0),
            (screen.height - 96.0).max(140.0),
            screen.left,
            screen.top,
        ),
        None => (1200.0, 800.0, 0.0, 0.0),
    };
    max_width = max_width.max(180.0);
    max_height = max_height.max(140.0);
    let image_width = item.width.max(1) as f64;
    let image_height = item.height.max(1) as f64;
    let scale = (max_width / image_width)
        .min(max_height / image_height)
        .min(1.6)
        .clamp(0.05, 1.6);
    let window_width = (image_width * scale).clamp(180.0, max_width);
    let window_height = (image_height * scale).clamp(140.0, max_height);
    let _ = window.set_size(LogicalSize::new(window_width, window_height));
    if let Some(screen) = &screen {
        let x = screen.left + (screen.width - window_width) / 2.0;
        let y = screen.top + (screen.height - window_height) / 2.0;
        let _ = window.set_position(LogicalPosition::new(x.max(left), y.max(top)));
    }
    state.suppress_hide_for(std::time::Duration::from_millis(600));
    window
        .show()
        .map_err(|error| format!("无法显示图片：{error}"))?;
    let _ = window.set_focus();
    let _ = state.app.emit("viewer-item", payload);
    Ok(())
}

pub fn close_viewer(state: &AppState) {
    // Hiding the viewer hands focus back to the app behind it; keep the panel
    // open instead of treating that handover as a real deactivation.
    state.suppress_hide_for(std::time::Duration::from_millis(700));
    if let Some(window) = state.app.get_webview_window("viewer") {
        let _ = window.hide();
    }
    if let Some(panel) = state.panel() {
        let _ = panel.show();
        let _ = panel.set_focus();
        let _ = panel.eval("window.dispatchEvent(new Event('clipsoon-focus-search'))");
    }
}
