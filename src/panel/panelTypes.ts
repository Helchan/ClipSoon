/** Shared panel-only types (kept out of usePanel to avoid circular imports). */

import type { StatusEvent } from "../types";

export interface PanelStatus {
  message: string;
  kind: StatusEvent["kind"];
}

export interface ConfirmState {
  title: string;
  body: string;
  confirmLabel: string;
  cancelLabel: string;
  danger: boolean;
}

export interface MenuState {
  x: number;
  y: number;
}

export interface SelectionState {
  selected: Set<string>;
  current: string | null;
  anchor: string | null;
}

export interface SelectionModifiers {
  toggle: boolean;
  range: boolean;
}

export type MoveMode = "replace" | "extend" | "add" | "addRange";

export type LoadMode = "reset" | "preserve";

/** Structural subset of React/native keyboard events used by the panel. */
export interface PanelKeyEvent {
  key: string;
  code?: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  preventDefault: () => void;
  isComposing?: boolean;
  keyCode?: number;
  nativeEvent?: { isComposing?: boolean; keyCode?: number };
}
