/** Applies platform metrics and theme tokens to the document root. */

import type { PlatformName, ThemeName } from "./types";

export function applyPlatform(platform: PlatformName): void {
  document.documentElement.dataset.platform = platform;
}

export function applyTheme(theme: ThemeName): void {
  document.documentElement.dataset.theme = theme;
}

export function isWindows(platform: PlatformName): boolean {
  return platform === "windows";
}

/** `⌘` on macOS, `Ctrl` elsewhere — used by the shortcut hints in the UI. */
export function commandKeyLabel(platform: PlatformName): string {
  return platform === "macos" ? "Command" : "Ctrl";
}

export function modifierSymbols(platform: PlatformName): string {
  return platform === "macos" ? "⌘⌥⇧⌃" : "Ctrl+Alt+Shift+Win";
}
