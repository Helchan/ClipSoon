//! Persisted user settings, compatible with the Python `settings.json` layout.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const WINDOWS_DEFAULT_HOTKEY: &str = "combo:ctrl+shift+space";
pub const MACOS_DEFAULT_HOTKEY: &str = "double:ctrl";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub hotkey: String,
    pub double_tap_interval_ms: i64,
    pub max_history_items: i64,
    pub retention_days: i64,
    pub paste_delay_ms: i64,
    pub image_batch_interval_ms: i64,
    pub paste_after_selection: bool,
    pub hide_on_deactivate: bool,
    pub capture_enabled: bool,
    pub remember_selection: bool,
    pub selection_memory_seconds: i64,
    pub launch_at_login: bool,
    pub panel_x: Option<i64>,
    pub panel_y: Option<i64>,
    pub theme: String,
    pub plain_text_compat_enabled: bool,
    pub plain_text_target_apps: Vec<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            hotkey: default_hotkey().to_string(),
            double_tap_interval_ms: 420,
            max_history_items: 500,
            retention_days: 90,
            paste_delay_ms: 180,
            image_batch_interval_ms: 100,
            paste_after_selection: true,
            hide_on_deactivate: true,
            capture_enabled: true,
            remember_selection: false,
            selection_memory_seconds: 3,
            launch_at_login: false,
            panel_x: None,
            panel_y: None,
            theme: "frosted".to_string(),
            plain_text_compat_enabled: false,
            plain_text_target_apps: Vec::new(),
        }
    }
}

pub fn default_hotkey() -> &'static str {
    if cfg!(target_os = "macos") {
        MACOS_DEFAULT_HOTKEY
    } else {
        WINDOWS_DEFAULT_HOTKEY
    }
}

impl AppSettings {
    /// Clamp and sanitize every field; unknown enum values fall back to defaults.
    pub fn validated(mut self) -> Self {
        if !valid_hotkey(&self.hotkey) {
            self.hotkey = default_hotkey().to_string();
        }
        self.double_tap_interval_ms = clamp(self.double_tap_interval_ms, 180, 900);
        self.max_history_items = clamp(self.max_history_items, 50, 10_000);
        self.retention_days = clamp(self.retention_days, 0, 3_650);
        self.paste_delay_ms = clamp(self.paste_delay_ms, 60, 2_000);
        self.image_batch_interval_ms = clamp(self.image_batch_interval_ms, 20, 1_000);
        self.selection_memory_seconds = clamp(self.selection_memory_seconds, 1, 300);
        self.panel_x = optional_coordinate(self.panel_x);
        self.panel_y = optional_coordinate(self.panel_y);
        if !matches!(self.theme.as_str(), "light" | "dark" | "frosted") {
            self.theme = "frosted".to_string();
        }
        self.plain_text_target_apps = normalize_windows_app_paths(&self.plain_text_target_apps);
        self
    }

    /// Hotkey label shown in the settings screen and tray tooltip.
    pub fn hotkey_label(&self) -> String {
        hotkey_label(&self.hotkey)
    }
}

fn clamp(value: i64, minimum: i64, maximum: i64) -> i64 {
    value.clamp(minimum, maximum)
}

fn optional_coordinate(value: Option<i64>) -> Option<i64> {
    value.map(|value| clamp(value, -100_000, 100_000))
}

/// `double:<modifier>` or `combo:<modifiers>+<key>`.
pub fn valid_hotkey(value: &str) -> bool {
    if let Some(rest) = value.strip_prefix("double:") {
        return matches!(rest, "ctrl" | "shift" | "alt" | "meta");
    }
    let Some(rest) = value.strip_prefix("combo:") else {
        return false;
    };
    let keys = parse_combo(rest);
    let modifiers = ["ctrl", "shift", "alt", "meta"];
    keys.iter().any(|key| modifiers.contains(&key.as_str()))
        && keys.iter().any(|key| !modifiers.contains(&key.as_str()))
}

pub fn parse_combo(value: &str) -> Vec<String> {
    value
        .split('+')
        .filter(|part| !part.is_empty())
        .map(|part| part.to_ascii_lowercase())
        .collect()
}

/// Human readable label, matching the Python `_hotkey_label` output.
pub fn hotkey_label(value: &str) -> String {
    if let Some(rest) = value.strip_prefix("double:") {
        let name = modifier_label(rest);
        return format!("双击 {}", name);
    }
    let Some(rest) = value.strip_prefix("combo:") else {
        return value.to_string();
    };
    parse_combo(rest)
        .iter()
        .map(|key| match key.as_str() {
            "ctrl" => "Ctrl".to_string(),
            "shift" => "Shift".to_string(),
            "alt" => "Alt".to_string(),
            "meta" => "Meta".to_string(),
            "space" => "Space".to_string(),
            other => {
                let mut chars = other.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

fn modifier_label(value: &str) -> &'static str {
    match value {
        "ctrl" => "Ctrl",
        "shift" => "Shift",
        "alt" => "Option",
        "meta" => "Command",
        _ => "Ctrl",
    }
}

/// Atomic JSON settings store, sharing the on-disk format of earlier versions.
pub struct SettingsStore {
    path: PathBuf,
    value: Mutex<AppSettings>,
}

impl SettingsStore {
    pub fn load(path: PathBuf) -> Self {
        let value = read_settings(&path);
        Self {
            path,
            value: Mutex::new(value),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get(&self) -> AppSettings {
        self.value
            .lock()
            .map(|value| value.clone())
            .unwrap_or_default()
    }

    pub fn save(&self, settings: &AppSettings) -> Result<AppSettings, String> {
        let settings = settings.clone().validated();
        write_settings(&self.path, &settings)?;
        if let Ok(mut value) = self.value.lock() {
            *value = settings.clone();
        }
        Ok(settings)
    }

    /// Apply a partial update, persist it and return the new settings.
    pub fn update(&self, patch: SettingsPatch) -> Result<AppSettings, String> {
        let mut next = self.get();
        patch.apply(&mut next);
        self.save(&next)
    }
}

fn read_settings(path: &Path) -> AppSettings {
    let Ok(payload) = std::fs::read_to_string(path) else {
        return AppSettings::default();
    };
    match serde_json::from_str::<AppSettings>(&payload) {
        Ok(settings) => settings.validated(),
        Err(_) => AppSettings::default(),
    }
}

fn write_settings(path: &Path, settings: &AppSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("无法创建设置目录：{error}"))?;
    }
    let mut payload = serde_json::to_string_pretty(settings)
        .map_err(|error| format!("无法序列化设置：{error}"))?;
    payload.push('\n');
    let temporary = path.with_extension(format!(
        "{}.tmp",
        path.extension()
            .and_then(|value| value.to_str())
            .unwrap_or("json")
    ));
    std::fs::write(&temporary, payload).map_err(|error| format!("无法写入设置：{error}"))?;
    std::fs::rename(&temporary, path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!("无法保存设置：{error}")
    })
}

/// Partial settings update coming from the settings screen.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SettingsPatch {
    pub hotkey: Option<String>,
    pub double_tap_interval_ms: Option<i64>,
    pub max_history_items: Option<i64>,
    pub retention_days: Option<i64>,
    pub paste_delay_ms: Option<i64>,
    pub image_batch_interval_ms: Option<i64>,
    pub paste_after_selection: Option<bool>,
    pub hide_on_deactivate: Option<bool>,
    pub capture_enabled: Option<bool>,
    pub remember_selection: Option<bool>,
    pub selection_memory_seconds: Option<i64>,
    pub launch_at_login: Option<bool>,
    pub panel_x: Option<i64>,
    pub panel_y: Option<i64>,
    pub theme: Option<String>,
    pub plain_text_compat_enabled: Option<bool>,
    pub plain_text_target_apps: Option<Vec<String>>,
}

impl SettingsPatch {
    fn apply(self, target: &mut AppSettings) {
        macro_rules! set {
            ($($field:ident),* $(,)?) => {
                $(if let Some(value) = self.$field { target.$field = value; })*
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
        // Panel coordinates are optional values; an explicit `None` is not
        // representable in a patch, so only non-null coordinates arrive here.
        if let Some(value) = self.panel_x {
            target.panel_x = Some(value);
        }
        if let Some(value) = self.panel_y {
            target.panel_y = Some(value);
        }
        if let Some(value) = self.plain_text_target_apps {
            target.plain_text_target_apps = value;
        }
    }
}

/// Normalize a persisted Windows executable identity without touching the FS.
pub fn normalize_windows_app_path(value: &str) -> String {
    let candidate = value.trim().trim_matches('"');
    if candidate.is_empty() || candidate.contains('\0') || candidate.chars().count() > 32_767 {
        return String::new();
    }
    let normalized = normalize_nt_path(candidate);
    let Some((drive, tail)) = split_drive(&normalized) else {
        return String::new();
    };
    if !tail.starts_with('\\') || !normalized.to_lowercase().ends_with(".exe") {
        return String::new();
    }
    let _ = drive;
    normalized
}

pub fn normalize_windows_app_paths(values: &[String]) -> Vec<String> {
    let mut normalized = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for entry in values {
        let path = normalize_windows_app_path(entry);
        if path.is_empty() {
            continue;
        }
        let identity = path.to_lowercase();
        if !seen.insert(identity) {
            continue;
        }
        normalized.push(path);
    }
    normalized
}

/// Minimal `ntpath.normpath` equivalent: separators unified, `.`/`..` resolved.
fn normalize_nt_path(path: &str) -> String {
    let unified = path.replace('/', "\\");
    let (prefix, rest) = match split_drive(&unified) {
        Some((drive, tail)) => (format!("{drive}\\"), tail),
        None => (String::new(), unified.as_str()),
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => continue,
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("\\");
    let drive_prefix = prefix.trim_end_matches('\\');
    if drive_prefix.is_empty() {
        joined
    } else {
        format!("{}\\{}", drive_prefix, joined)
    }
}

/// Split `C:\folder\file.exe` into ("C:", "\folder\file.exe").
fn split_drive(path: &str) -> Option<(String, &str)> {
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let rest = &path[2..];
        return Some((path[..2].to_string(), rest));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_released_build() {
        let settings = AppSettings::default();
        assert_eq!(settings.max_history_items, 500);
        assert_eq!(settings.retention_days, 90);
        assert_eq!(settings.paste_delay_ms, 180);
        assert_eq!(settings.image_batch_interval_ms, 100);
        assert_eq!(settings.theme, "frosted");
        assert!(settings.capture_enabled);
        assert!(settings.paste_after_selection);
        assert!(settings.hide_on_deactivate);
        assert!(!settings.remember_selection);
    }

    #[test]
    fn clamps_out_of_range_values() {
        let settings = AppSettings {
            max_history_items: 1,
            retention_days: -5,
            paste_delay_ms: 10,
            image_batch_interval_ms: 10_000,
            double_tap_interval_ms: 5,
            selection_memory_seconds: 0,
            ..AppSettings::default()
        }
        .validated();
        assert_eq!(settings.max_history_items, 50);
        assert_eq!(settings.retention_days, 0);
        assert_eq!(settings.paste_delay_ms, 60);
        assert_eq!(settings.image_batch_interval_ms, 1_000);
        assert_eq!(settings.double_tap_interval_ms, 180);
        assert_eq!(settings.selection_memory_seconds, 1);
    }

    #[test]
    fn image_batch_interval_keeps_in_range_values() {
        let settings = AppSettings {
            image_batch_interval_ms: 350,
            ..AppSettings::default()
        }
        .validated();
        assert_eq!(settings.image_batch_interval_ms, 350);
    }

    #[test]
    fn invalid_theme_and_hotkey_fall_back() {
        let settings = AppSettings {
            theme: "neon".into(),
            hotkey: "double:nope".into(),
            ..AppSettings::default()
        }
        .validated();
        assert_eq!(settings.theme, "frosted");
        assert_eq!(settings.hotkey, default_hotkey());
    }

    #[test]
    fn hotkey_validation_and_labels() {
        assert!(valid_hotkey("double:ctrl"));
        assert!(valid_hotkey("double:shift"));
        assert!(!valid_hotkey("double:space"));
        assert!(valid_hotkey("combo:ctrl+shift+space"));
        assert!(!valid_hotkey("combo:space"));
        assert!(!valid_hotkey("combo:ctrl"));
        assert!(!valid_hotkey("ctrl+shift+space"));
        assert_eq!(hotkey_label("double:ctrl"), "双击 Ctrl");
        assert_eq!(
            hotkey_label("combo:ctrl+shift+space"),
            "Ctrl + Shift + Space"
        );
        assert_eq!(hotkey_label("combo:alt+f"), "Alt + F");
    }

    #[test]
    fn windows_app_paths_are_normalized_and_deduped() {
        assert_eq!(
            normalize_windows_app_path(r#"  "C:/Program Files/App/app.exe" "#),
            r"C:\Program Files\App\app.exe"
        );
        assert_eq!(normalize_windows_app_path("app.exe"), "");
        assert_eq!(normalize_windows_app_path(r"C:\app\app.txt"), "");
        let normalized = normalize_windows_app_paths(&[
            r"C:\App\APP.EXE".into(),
            r"c:\app\app.exe".into(),
            r"D:\tools\term.exe".into(),
            "garbage".into(),
        ]);
        assert_eq!(normalized, vec![r"C:\App\APP.EXE", r"D:\tools\term.exe"]);
    }

    #[test]
    fn settings_round_trip_preserves_fields() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let store = SettingsStore::load(path.clone());
        let saved = store
            .update(SettingsPatch {
                theme: Some("dark".into()),
                max_history_items: Some(320),
                ..SettingsPatch::default()
            })
            .unwrap();
        assert_eq!(saved.theme, "dark");
        assert_eq!(saved.max_history_items, 320);
        let reloaded = SettingsStore::load(path).get();
        assert_eq!(reloaded.theme, "dark");
        assert_eq!(reloaded.max_history_items, 320);
    }

    #[test]
    fn unknown_settings_file_values_are_ignored() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(&path, br#"{"theme":"dark","removed_effect":true}"#).unwrap();
        let settings = SettingsStore::load(path).get();
        assert_eq!(settings.theme, "dark");
        assert_eq!(settings.max_history_items, 500);
    }
}
