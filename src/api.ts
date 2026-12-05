/** Typed wrappers around the Rust commands and events. */

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AccessibilityStatus,
  Bootstrap,
  ClipItem,
  HistoryFilter,
  SendOutcome,
  Settings,
  SettingsPatch,
  SettingsSnapshot,
  StatusEvent,
  ViewerPayload,
} from "./types";

export const api = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),
  listClips: (limit?: number) => invoke<ClipItem[]>("list_clips", { limit: limit ?? null }),
  searchClips: (query: string, filter: HistoryFilter, limit?: number) =>
    invoke<ClipItem[]>("search_clips", { query, filter, limit: limit ?? null }),
  setFavorite: (ids: string[], favorite: boolean) =>
    invoke<void>("set_favorite", { ids, favorite }),
  deleteClips: (ids: string[]) => invoke<void>("delete_clips", { ids }),
  clearHistory: (scope: HistoryFilter) => invoke<number>("clear_history", { scope }),
  sendClips: (ids: string[]) => invoke<SendOutcome>("send_clips", { ids }),
  hidePanel: () => invoke<void>("hide_panel"),
  showPanel: () => invoke<void>("show_panel"),
  togglePanel: () => invoke<void>("toggle_panel"),
  openSettings: () => invoke<void>("open_settings"),
  focusSettingsWindow: () => invoke<void>("focus_settings_window"),
  closeSettings: () => invoke<void>("close_settings"),
  settingsSnapshot: () => invoke<SettingsSnapshot>("settings_snapshot"),
  updateSettings: (patch: SettingsPatch) => invoke<Settings>("update_settings", { patch }),
  resetSettings: () => invoke<Settings>("reset_settings"),
  openDataDir: () => invoke<void>("open_data_dir"),
  requestAccessibility: (reset: boolean) => invoke<boolean>("request_accessibility", { reset }),
  recheckAccessibility: () => invoke<AccessibilityStatus>("recheck_accessibility"),
  restartApp: () => invoke<void>("restart_app"),
  imageThumbnail: (id: string, targetPx: number) =>
    invoke<string | null>("image_thumbnail", { id, targetPx }),
  imagePreview: (id: string, maxEdge: number) =>
    invoke<string | null>("image_preview", { id, maxEdge }),
  imageFull: (id: string) => invoke<ArrayBuffer>("image_full", { id }),
  previewTextFile: (path: string, limit: number) =>
    invoke<string>("preview_text_file", { path, limit }),
  openImageViewer: (id: string) => invoke<void>("open_image_viewer", { id }),
  closeImageViewer: () => invoke<void>("close_image_viewer"),
  viewerPayload: () => invoke<ViewerPayload | null>("viewer_payload"),
  setPanelPosition: (x: number, y: number) => invoke<void>("set_panel_position", { x, y }),
  notifyPanelReady: () => invoke<void>("panel_ready"),
  reportStatus: (message: string, kind: StatusEvent["kind"]) =>
    invoke<void>("report_status", { message, kind }),
};

export const events = {
  clipsChanged: (handler: () => void): Promise<UnlistenFn> =>
    listen("clips-changed", handler),
  status: (handler: (event: StatusEvent) => void): Promise<UnlistenFn> =>
    listen<StatusEvent>("status", (event) => handler(event.payload)),
  panelShown: (handler: () => void): Promise<UnlistenFn> => listen("panel-shown", handler),
  panelHidden: (handler: () => void): Promise<UnlistenFn> => listen("panel-hidden", handler),
  captureState: (handler: (enabled: boolean) => void): Promise<UnlistenFn> =>
    listen<boolean>("capture-state", (event) => handler(event.payload)),
  settingsChanged: (handler: (settings: Settings) => void): Promise<UnlistenFn> =>
    listen<Settings>("settings-changed", (event) => handler(event.payload)),
  settingsFocusChanged: (handler: (focused: boolean) => void): Promise<UnlistenFn> =>
    getCurrentWindow().onFocusChanged((event) => handler(event.payload)),
  viewerItem: (handler: (payload: ViewerPayload) => void): Promise<UnlistenFn> =>
    listen<ViewerPayload>("viewer-item", (event) => handler(event.payload)),
};
