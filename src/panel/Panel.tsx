/** Main clipboard history panel: layout, drag-to-move and menu wiring. */

import { type MouseEvent, useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api } from "../api";
import { FILTER_LABELS, FILTER_ORDER } from "../types";
import { ClipList } from "./ClipList";
import { ConfirmDialog } from "./ConfirmDialog";
import { ContextMenu, type MenuEntry } from "./ContextMenu";
import { EmptyState } from "./EmptyState";
import { Preview } from "./Preview";
import {
  CheckSquareIcon,
  DeleteIcon,
  GearIcon,
  SearchIcon,
  StarIcon,
  TrashIcon,
  UnfavoriteIcon,
} from "./icons";
import { menuShortcuts } from "./shortcuts";
import { usePanel } from "./usePanel";
import "./panel.css";
import "./menu.css";

export default function Panel() {
  const panel = usePanel();
  // While the settings window is open the panel is intentionally blurred and
  // non-interactive (ui-spec §9.6).
  const [settingsOpen, setSettingsOpen] = useState(false);
  useEffect(() => {
    const onSettingsOpen = (event: Event) => {
      const detail = (event as CustomEvent<{ open?: boolean }>).detail;
      setSettingsOpen(Boolean(detail?.open));
    };
    window.addEventListener("clipsoon-settings-open", onSettingsOpen);
    return () => window.removeEventListener("clipsoon-settings-open", onSettingsOpen);
  }, []);
  const shortcuts = menuShortcuts(panel.platform);

  // Persist the window position after moves started by `startDragging()` (§15.2).
  useEffect(() => {
    const appWindow = getCurrentWindow();
    let disposed = false;
    let unlisten: (() => void) | undefined;
    let timer: number | null = null;
    let pending: { x: number; y: number } | null = null;

    const flush = () => {
      timer = null;
      const next = pending;
      pending = null;
      if (!next) {
        return;
      }
      // onMoved reports physical pixels; settings store logical coordinates.
      void appWindow
        .scaleFactor()
        .then((value) => value || 1)
        .catch(() => 1)
        .then((scale) =>
          api.setPanelPosition(
            Math.round(next.x / scale),
            Math.round(next.y / scale),
          ),
        )
        .catch(() => {
          // Position persistence is best-effort.
        });
    };

    void appWindow
      .onMoved(({ payload }) => {
        pending = { x: payload.x, y: payload.y };
        if (timer === null) {
          timer = window.setTimeout(flush, 180);
        }
      })
      .then((stop) => {
        if (disposed) {
          stop();
        } else {
          unlisten = stop;
        }
      })
      .catch(() => {
        // Window move events are unavailable in the browser preview.
      });

    return () => {
      disposed = true;
      if (timer !== null) {
        window.clearTimeout(timer);
      }
      unlisten?.();
    };
  }, []);

  const handleCardMouseDown = (event: MouseEvent<HTMLDivElement>) => {
    if (event.button !== 0) {
      return;
    }
    const target = event.target as HTMLElement;
    if (
      target.closest(
        "input, button, .clip-row, .clip-list, .detail-pane, .empty-state, .filter-count, .search-row, .panel-footer, .cs-menu, .panel-modal",
      )
    ) {
      return;
    }
    event.preventDefault();
    void getCurrentWindow()
      .startDragging()
      .catch((error) => {
        console.error("无法拖动面板", error);
      });
  };

  const selected = panel.selectedItems;
  const menuEntries: MenuEntry[] = [
    {
      kind: "item",
      key: "select-all",
      label: "全选",
      shortcut: shortcuts.selectAll,
      icon: <CheckSquareIcon />,
      disabled: panel.items.length === 0,
    },
    { kind: "separator", key: "sep-1" },
    {
      kind: "item",
      key: "favorite",
      label: "收藏",
      shortcut: shortcuts.favorite,
      icon: <StarIcon size={14} />,
      disabled:
        selected.length === 0 || selected.every((item) => item.is_favorite),
    },
    {
      kind: "item",
      key: "unfavorite",
      label: "取消收藏",
      shortcut: shortcuts.unfavorite,
      icon: <UnfavoriteIcon />,
      disabled:
        selected.length === 0 || selected.every((item) => !item.is_favorite),
    },
    { kind: "separator", key: "sep-2" },
    {
      kind: "item",
      key: "delete",
      label: "删除",
      shortcut: shortcuts.remove,
      icon: <DeleteIcon />,
      disabled: selected.length === 0,
    },
    {
      kind: "item",
      key: "clear",
      label: "清空",
      shortcut: shortcuts.clear,
      icon: <TrashIcon />,
    },
    {
      kind: "item",
      key: "clear-nf",
      label: "清空NF",
      shortcut: shortcuts.clearNonFavorites,
      icon: <TrashIcon />,
    },
    { kind: "separator", key: "sep-3" },
    {
      kind: "item",
      key: "settings",
      label: "设置",
      shortcut: shortcuts.settings,
      icon: <GearIcon />,
    },
  ];

  const handleMenuSelect = (key: string) => {
    switch (key) {
      case "select-all":
        panel.selectAll();
        break;
      case "favorite":
        void panel.favorite(true);
        break;
      case "unfavorite":
        void panel.favorite(false);
        break;
      case "delete":
        void panel.removeSelected();
        break;
      case "clear":
        panel.requestClearTab();
        break;
      case "clear-nf":
        panel.requestClearNonFavorites();
        break;
      case "settings":
        panel.openSettings();
        break;
      default:
        break;
    }
  };

  const showEmpty = panel.items.length === 0 && !panel.loading;

  return (
    <div className="panel-window">
      <div
        className="panel-card frosted-shell"
        onMouseDown={handleCardMouseDown}
        onKeyDown={panel.handleKeyDown}
        onContextMenu={(event) => event.preventDefault()}
      >
        <div className="panel-body">
          <div className="search-row">
            <button
              type="button"
              className="search-icon"
              title="打开设置"
              aria-label="打开设置"
              tabIndex={-1}
              onMouseDown={(event) => event.preventDefault()}
              onClick={panel.openSettings}
            >
              <SearchIcon />
            </button>
            <input
              ref={panel.inputRef}
              className="search-input"
              type="search"
              value={panel.query}
              placeholder="搜索剪贴板历史…"
              aria-label="搜索剪贴板历史"
              spellCheck={false}
              autoComplete="off"
              autoCorrect="off"
              autoCapitalize="off"
              onChange={(event) => panel.setQuery(event.target.value)}
            />
          </div>
          <div className="divider-h" />
          <div className="filters-row">
            {FILTER_ORDER.map((value) => (
              <button
                key={value}
                type="button"
                className={`filter-chip${
                  panel.filter === value ? " is-active" : ""
                }`}
                aria-pressed={panel.filter === value}
                tabIndex={-1}
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => panel.setFilter(value)}
              >
                {FILTER_LABELS[value]}
              </button>
            ))}
            <span className="filter-count">{panel.items.length} 条</span>
          </div>
          <div className="content-row">
            {showEmpty ? (
              <EmptyState
                query={panel.query}
                filter={panel.filter}
                hasHistory={panel.hasHistory}
                onClearSearch={() => {
                  panel.setQuery("");
                  panel.focusSearch(false);
                }}
              />
            ) : (
              <>
                <ClipList
                  items={panel.items}
                  selectedIds={panel.selectedIds}
                  currentId={panel.currentId}
                  resetToken={panel.resetToken}
                  onSelect={panel.selectItem}
                  onActivate={(item) => panel.send([item.id])}
                  onContextMenu={panel.openListMenu}
                />
                <div className="divider-v" />
                <Preview
                  selection={selected}
                  onOpenViewer={panel.openViewer}
                  onClearSearchSelection={panel.clearSearchSelection}
                />
              </>
            )}
          </div>
          <div className="divider-h" />
          <div className="panel-footer">
            {panel.status ? (
              <span className={`panel-status is-${panel.status.kind}`}>
                {panel.status.message}
              </span>
            ) : null}
            {panel.captureEnabled ? null : (
              <span className="panel-paused">已暂停采集</span>
            )}
            <span className="panel-hints">
              ↑↓ 选择  |  ↵ 发送  |  Esc 隐藏
              {panel.version ? `  |  v${panel.version}` : ""}
            </span>
          </div>
        </div>
        {panel.menu ? (
          <ContextMenu
            x={panel.menu.x}
            y={panel.menu.y}
            entries={menuEntries}
            onSelect={handleMenuSelect}
            onClose={panel.closeListMenu}
          />
        ) : null}
        {panel.confirm ? (
          <ConfirmDialog
            state={panel.confirm}
            onConfirm={() => panel.resolveConfirm(true)}
            onCancel={() => panel.resolveConfirm(false)}
          />
        ) : null}
        {settingsOpen ? <div className="settings-veil" aria-hidden="true" /> : null}
      </div>
    </div>
  );
}
