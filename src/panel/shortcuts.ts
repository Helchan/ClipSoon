/** Display-only shortcut labels for the list context menu (ui-spec §8.1 / §14). */

import type { PlatformName } from "../types";

export interface MenuShortcuts {
  selectAll: string;
  favorite: string;
  unfavorite: string;
  remove: string;
  clear: string;
  clearNonFavorites: string;
  settings: string;
}

export function menuShortcuts(platform: PlatformName): MenuShortcuts {
  if (platform === "macos") {
    return {
      selectAll: "⌘A",
      favorite: "⌘D",
      unfavorite: "⇧⌘D",
      remove: "⌘⌫",
      clear: "⇧⌘⌫",
      clearNonFavorites: "⌥⌘N",
      settings: "⌘,",
    };
  }
  return {
    selectAll: "Ctrl+A",
    favorite: "Ctrl+D",
    unfavorite: "Ctrl+⇧+D",
    remove: "Del",
    clear: "Ctrl+⇧+Del",
    clearNonFavorites: "Ctrl+Alt+N",
    settings: "Ctrl+,",
  };
}
