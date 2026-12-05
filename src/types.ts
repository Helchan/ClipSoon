/** Shared IPC types. Field names mirror the Rust backend (snake_case). */

export type ClipKind = "text" | "image" | "files";

export type HistoryFilter = "all" | "favorites" | "text" | "image" | "files";

export type ThemeName = "frosted" | "light" | "dark";

export type PlatformName = "macos" | "windows" | "linux";

export interface ClipItem {
  id: string;
  kind: ClipKind;
  content_hash: string;
  created_at: number;
  updated_at: number;
  text: string;
  files: string[];
  image_path: string;
  mime_type: string;
  width: number;
  height: number;
  byte_size: number;
  source_app: string;
  is_favorite: boolean;
  use_count: number;
  last_used_at: number;
  title: string;
  detail: string;
}

export interface Settings {
  hotkey: string;
  double_tap_interval_ms: number;
  max_history_items: number;
  retention_days: number;
  paste_delay_ms: number;
  image_batch_interval_ms: number;
  paste_after_selection: boolean;
  hide_on_deactivate: boolean;
  capture_enabled: boolean;
  remember_selection: boolean;
  selection_memory_seconds: number;
  launch_at_login: boolean;
  panel_x: number | null;
  panel_y: number | null;
  theme: ThemeName;
  plain_text_compat_enabled: boolean;
  plain_text_target_apps: string[];
}

export type SettingsPatch = Partial<Settings>;

export interface Bootstrap {
  items: ClipItem[];
  settings: Settings;
  version: string;
  platform: PlatformName;
  hotkey_label: string;
  accessibility_trusted: boolean;
  data_dir: string;
}

export interface SettingsSnapshot {
  settings: Settings;
  version: string;
  platform: PlatformName;
  hotkey_label: string;
  accessibility_trusted: boolean;
  data_dir: string;
  hotkey_supported: boolean;
  /** 全局快捷键监听是否已安装。 */
  hotkey_active: boolean;
}

export interface AccessibilityStatus {
  trusted: boolean;
  restart_required: boolean;
}

export interface SendOutcome {
  message: string;
  success: boolean;
}

export interface ViewerPayload {
  item_id: string;
  title: string;
  image_path: string;
  width: number;
  height: number;
}

export interface StatusEvent {
  message: string;
  kind: "info" | "success" | "error";
  timeout_ms?: number;
}

export const FILTER_LABELS: Record<HistoryFilter, string> = {
  favorites: "收藏",
  all: "全部",
  text: "文本",
  image: "截图",
  files: "文件",
};

/** Tab order used by the filter row and by Tab / Shift+Tab cycling. */
export const FILTER_ORDER: HistoryFilter[] = ["favorites", "all", "text", "image", "files"];
