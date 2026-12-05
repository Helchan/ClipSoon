/** Keyboard semantics for the panel (ui-spec §7.2 and §8.4). */

import { useCallback } from "react";
import type { PlatformName } from "../types";
import type {
  ConfirmState,
  MenuState,
  MoveMode,
  PanelKeyEvent,
} from "./panelTypes";

interface KeyboardOptions {
  platformRef: { readonly current: PlatformName };
  confirmRef: { readonly current: ConfirmState | null };
  menuRef: { readonly current: MenuState | null };
  resolveConfirm: (accepted: boolean) => void;
  closeListMenu: () => void;
  hidePanel: () => void;
  send: () => void;
  cycleFilter: (direction: 1 | -1) => void;
  moveCurrent: (delta: number, mode: MoveMode) => void;
  selectAll: () => void;
  favorite: (favorite: boolean) => Promise<void>;
  openSettings: () => void;
  requestClearNonFavorites: () => void;
  requestClearTab: () => void;
  removeSelected: () => Promise<void>;
}

/** Option+N on macOS can report "Dead"; fall back to the physical key code. */
function isKeyN(event: PanelKeyEvent): boolean {
  return event.key.toLowerCase() === "n" || event.code === "KeyN";
}

export function usePanelKeyboard({
  platformRef,
  confirmRef,
  menuRef,
  resolveConfirm,
  closeListMenu,
  hidePanel,
  send,
  cycleFilter,
  moveCurrent,
  selectAll,
  favorite,
  openSettings,
  requestClearNonFavorites,
  requestClearTab,
  removeSelected,
}: KeyboardOptions) {
  return useCallback(
    (event: PanelKeyEvent) => {
      const composing =
        event.nativeEvent?.isComposing ?? event.isComposing ?? false;
      const keyCode = event.nativeEvent?.keyCode ?? event.keyCode ?? 0;
      if (composing || keyCode === 229) {
        return;
      }

      if (confirmRef.current) {
        if (event.key === "Escape") {
          event.preventDefault();
          resolveConfirm(false);
        }
        // Enter activates the focused button (default: cancel, per §11).
        return;
      }

      if (menuRef.current) {
        if (event.key === "Escape") {
          event.preventDefault();
          closeListMenu();
        }
        return;
      }

      const isMac = platformRef.current === "macos";
      const mod = isMac ? event.metaKey : event.ctrlKey;

      if (event.key === "Escape") {
        event.preventDefault();
        hidePanel();
        return;
      }
      if (event.key === "Enter") {
        event.preventDefault();
        send();
        return;
      }
      if (event.key === "Tab") {
        event.preventDefault();
        cycleFilter(event.shiftKey ? -1 : 1);
        return;
      }
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const delta = event.key === "ArrowDown" ? 1 : -1;
        const mode: MoveMode =
          mod && event.shiftKey
            ? "addRange"
            : mod
              ? "add"
              : event.shiftKey
                ? "extend"
                : "replace";
        moveCurrent(delta, mode);
        return;
      }
      if (mod && !event.altKey && event.key.toLowerCase() === "a") {
        event.preventDefault();
        selectAll();
        return;
      }
      if (mod && !event.altKey && event.key.toLowerCase() === "d") {
        event.preventDefault();
        void favorite(!event.shiftKey);
        return;
      }
      if (mod && event.key === ",") {
        event.preventDefault();
        openSettings();
        return;
      }
      if (mod && event.altKey && isKeyN(event)) {
        event.preventDefault();
        requestClearNonFavorites();
        return;
      }
      if (
        mod &&
        event.shiftKey &&
        (event.key === "Delete" || event.key === "Backspace")
      ) {
        event.preventDefault();
        requestClearTab();
        return;
      }
      if (isMac) {
        if (
          mod &&
          !event.shiftKey &&
          (event.key === "Delete" || event.key === "Backspace")
        ) {
          event.preventDefault();
          void removeSelected();
        }
        return;
      }
      if (!mod && !event.shiftKey && event.key === "Delete") {
        event.preventDefault();
        void removeSelected();
      }
    },
    [
      closeListMenu,
      cycleFilter,
      favorite,
      hidePanel,
      menuRef,
      moveCurrent,
      openSettings,
      platformRef,
      confirmRef,
      removeSelected,
      requestClearNonFavorites,
      requestClearTab,
      resolveConfirm,
      selectAll,
      send,
    ],
  );
}
