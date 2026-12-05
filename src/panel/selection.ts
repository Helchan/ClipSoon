/** Pure selection arithmetic: keyboard navigation, range and toggle selection. */

import type { ClipItem } from "../types";
import type {
  MoveMode,
  SelectionModifiers,
  SelectionState,
} from "./panelTypes";

export function emptySelection(): SelectionState {
  return { selected: new Set(), current: null, anchor: null };
}

export function resetSelection(list: ClipItem[]): SelectionState {
  const first = list[0]?.id ?? null;
  return {
    selected: first ? new Set([first]) : new Set(),
    current: first,
    anchor: first,
  };
}

/** ui-spec §7.5: keep surviving ids, otherwise fall back to a row. */
export function restoreSelection(
  previous: SelectionState,
  list: ClipItem[],
  fallbackRow: number | null,
): SelectionState {
  const available = new Set(list.map((item) => item.id));
  const kept = [...previous.selected].filter((id) => available.has(id));
  if (kept.length > 0) {
    const current =
      previous.current && available.has(previous.current)
        ? previous.current
        : kept[0];
    const anchor =
      previous.anchor && available.has(previous.anchor)
        ? previous.anchor
        : kept[0];
    return { selected: new Set(kept), current, anchor };
  }
  if (list.length === 0) {
    return emptySelection();
  }
  const index = Math.min(Math.max(fallbackRow ?? 0, 0), list.length - 1);
  const id = list[index].id;
  return { selected: new Set([id]), current: id, anchor: id };
}

export function selectRow(
  previous: SelectionState,
  list: ClipItem[],
  itemId: string,
  modifiers: SelectionModifiers,
): SelectionState | null {
  const index = list.findIndex((entry) => entry.id === itemId);
  if (index < 0) {
    return null;
  }

  if (modifiers.range) {
    const anchorId = previous.anchor ?? previous.current ?? itemId;
    const anchorIndex = list.findIndex((entry) => entry.id === anchorId);
    const from = anchorIndex < 0 ? index : anchorIndex;
    const start = Math.min(from, index);
    const end = Math.max(from, index);
    return {
      selected: new Set(list.slice(start, end + 1).map((entry) => entry.id)),
      current: itemId,
      anchor: list[from].id,
    };
  }

  if (modifiers.toggle) {
    const selected = new Set(previous.selected);
    if (selected.has(itemId)) {
      selected.delete(itemId);
    } else {
      selected.add(itemId);
    }
    return { selected, current: itemId, anchor: itemId };
  }

  return { selected: new Set([itemId]), current: itemId, anchor: itemId };
}

export function moveSelection(
  previous: SelectionState,
  list: ClipItem[],
  delta: number,
  mode: MoveMode,
): SelectionState | null {
  if (list.length === 0) {
    return null;
  }
  const currentIndex = previous.current
    ? list.findIndex((entry) => entry.id === previous.current)
    : -1;
  const base = currentIndex < 0 ? (delta > 0 ? -1 : list.length) : currentIndex;
  const targetIndex = Math.min(Math.max(base + delta, 0), list.length - 1);
  const target = list[targetIndex];

  if (mode === "replace") {
    return { selected: new Set([target.id]), current: target.id, anchor: target.id };
  }

  if (mode === "add") {
    const selected = new Set(previous.selected);
    selected.add(target.id);
    return { selected, current: target.id, anchor: target.id };
  }

  const anchorId = previous.anchor ?? previous.current ?? target.id;
  const anchorIndex = list.findIndex((entry) => entry.id === anchorId);
  const from = anchorIndex < 0 ? targetIndex : anchorIndex;
  const start = Math.min(from, targetIndex);
  const end = Math.max(from, targetIndex);
  const range = list.slice(start, end + 1).map((entry) => entry.id);

  if (mode === "extend") {
    return {
      selected: new Set(range),
      current: target.id,
      anchor: list[from].id,
    };
  }

  const selected = new Set(previous.selected);
  range.forEach((id) => selected.add(id));
  return { selected, current: target.id, anchor: list[from].id };
}

/** ui-spec §7.2: current row is kept, anchor resets to the first row. */
export function selectAllRows(
  list: ClipItem[],
  current: string | null,
): SelectionState | null {
  if (list.length === 0) {
    return null;
  }
  const selected = new Set(list.map((item) => item.id));
  return {
    selected,
    current: current && selected.has(current) ? current : list[0].id,
    anchor: list[0].id,
  };
}
