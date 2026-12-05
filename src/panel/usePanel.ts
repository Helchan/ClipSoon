/** State, data loading, actions and event wiring for the main panel. */

import { useCallback, useEffect, useRef, useState } from "react";
import { api, events } from "../api";
import { applyPlatform, applyTheme } from "../theme";
import {
  FILTER_ORDER,
  type ClipItem,
  type HistoryFilter,
  type PlatformName,
} from "../types";
import type {
  ConfirmState,
  LoadMode,
  MenuState,
  MoveMode,
  PanelKeyEvent,
  PanelStatus,
  SelectionModifiers,
  SelectionState,
} from "./panelTypes";
import {
  emptySelection,
  moveSelection,
  resetSelection,
  restoreSelection,
  selectAllRows,
  selectRow,
} from "./selection";
import { usePanelKeyboard } from "./usePanelKeyboard";

export type {
  ConfirmState,
  MenuState,
  PanelStatus,
  SelectionModifiers,
} from "./panelTypes";

/** Search result ceiling from ui-spec §16. */
const SEARCH_LIMIT = 500;

const CLEAR_BODIES: Record<HistoryFilter, string> = {
  favorites: "清空收藏历史？此操作无法撤销。",
  all: "清空全部剪贴板历史？此操作无法撤销。",
  text: "清空剪切板文本历史？此操作无法撤销。",
  image: "清空剪切板截图历史？此操作无法撤销。",
  files: "清空剪切板文件历史？此操作无法撤销。",
};

export function usePanel() {
  const [items, setItems] = useState<ClipItem[]>([]);
  const [query, setQueryValue] = useState("");
  const [filter, setFilterValue] = useState<HistoryFilter>("all");
  const [selection, setSelection] = useState<SelectionState>(emptySelection);
  const [status, setStatus] = useState<PanelStatus | null>(null);
  const [captureEnabled, setCaptureEnabled] = useState(true);
  const [version, setVersion] = useState("");
  const [platform, setPlatform] = useState<PlatformName>("macos");
  const [hasHistory, setHasHistory] = useState(false);
  const [loading, setLoading] = useState(true);
  const [bootstrapped, setBootstrapped] = useState(false);
  const [resetToken, setResetToken] = useState(0);
  const [confirm, setConfirm] = useState<ConfirmState | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);

  const inputRef = useRef<HTMLInputElement>(null);
  const itemsRef = useRef<ClipItem[]>([]);
  const selectionRef = useRef<SelectionState>(emptySelection());
  const queryRef = useRef("");
  const filterRef = useRef<HistoryFilter>("all");
  const platformRef = useRef<PlatformName>("macos");
  const loadSeqRef = useRef(0);
  const pendingFallbackRef = useRef<number | null>(null);
  const confirmRef = useRef<ConfirmState | null>(null);
  const confirmActionRef = useRef<(() => void) | null>(null);
  const menuRef = useRef<MenuState | null>(null);
  const statusTimerRef = useRef<number | null>(null);
  const focusSearchRef = useRef<(selectAll: boolean) => void>(() => {});
  const reloadRef = useRef<(mode: LoadMode) => Promise<void>>(async () => {});
  const handleKeyDownRef = useRef<(event: PanelKeyEvent) => void>(() => {});
  // "记住上次状态": snapshot taken on hide, consumed by the next show when it is
  // still inside `selection_memory_seconds` (ui-spec §7.6).
  const rememberRef = useRef(false);
  const memorySecondsRef = useRef(3);
  const hiddenSnapshotRef = useRef<{
    filter: HistoryFilter;
    query: string;
    selection: SelectionState;
    at: number;
  } | null>(null);
  const pendingRestoreRef = useRef<SelectionState | null>(null);

  const focusSearch = useCallback((selectAll: boolean) => {
    const input = inputRef.current;
    if (!input) {
      return;
    }
    input.focus({ preventScroll: true });
    if (selectAll) {
      input.select();
    }
  }, []);
  focusSearchRef.current = focusSearch;

  const commitSelection = useCallback((next: SelectionState) => {
    selectionRef.current = next;
    setSelection(next);
  }, []);

  const commitMenu = useCallback((next: MenuState | null) => {
    menuRef.current = next;
    setMenu(next);
  }, []);

  const commitConfirm = useCallback((next: ConfirmState | null) => {
    confirmRef.current = next;
    setConfirm(next);
  }, []);

  const showStatus = useCallback(
    (message: string, kind: PanelStatus["kind"], timeoutMs: number) => {
      if (statusTimerRef.current !== null) {
        window.clearTimeout(statusTimerRef.current);
        statusTimerRef.current = null;
      }
      if (!message) {
        setStatus(null);
        return;
      }
      setStatus({ message, kind });
      if (timeoutMs > 0) {
        statusTimerRef.current = window.setTimeout(() => {
          statusTimerRef.current = null;
          setStatus(null);
        }, timeoutMs);
      }
    },
    [],
  );

  const applySelectionReset = useCallback(
    (list: ClipItem[]) => {
      commitSelection(resetSelection(list));
    },
    [commitSelection],
  );

  const reload = useCallback(
    async (mode: LoadMode) => {
      const sequence = ++loadSeqRef.current;
      const nextQuery = queryRef.current;
      const nextFilter = filterRef.current;
      setLoading(true);
      try {
        const next = await api.searchClips(nextQuery, nextFilter, SEARCH_LIMIT);
        if (sequence !== loadSeqRef.current) {
          return;
        }
        const fallbackRow = pendingFallbackRef.current;
        pendingFallbackRef.current = null;
        itemsRef.current = next;
        setItems(next);
        if (nextFilter === "all" && nextQuery.trim() === "") {
          setHasHistory(next.length > 0);
        }
        const pendingRestore = pendingRestoreRef.current;
        if (mode === "reset" && pendingRestore) {
          pendingRestoreRef.current = null;
          commitSelection(restoreSelection(pendingRestore, next, fallbackRow));
        } else if (mode === "reset") {
          applySelectionReset(next);
        } else {
          commitSelection(restoreSelection(selectionRef.current, next, fallbackRow));
        }
      } catch (error) {
        console.error("无法加载剪贴板历史", error);
      } finally {
        if (sequence === loadSeqRef.current) {
          setLoading(false);
        }
      }
    },
    [applySelectionReset, commitSelection],
  );
  reloadRef.current = reload;

  const setQuery = useCallback((next: string) => {
    if (next === queryRef.current) {
      return;
    }
    queryRef.current = next;
    setQueryValue(next);
  }, []);

  const setFilter = useCallback((next: HistoryFilter) => {
    if (next === filterRef.current) {
      focusSearchRef.current(false);
      return;
    }
    filterRef.current = next;
    setFilterValue(next);
    window.setTimeout(() => focusSearchRef.current(false), 0);
  }, []);

  const cycleFilter = useCallback(
    (direction: 1 | -1) => {
      const index = FILTER_ORDER.indexOf(filterRef.current);
      const length = FILTER_ORDER.length;
      const next = FILTER_ORDER[(index + direction + length) % length];
      setFilter(next);
    },
    [setFilter],
  );

  const selectItem = useCallback(
    (item: ClipItem, modifiers: SelectionModifiers) => {
      const next = selectRow(
        selectionRef.current,
        itemsRef.current,
        item.id,
        modifiers,
      );
      if (next) {
        commitSelection(next);
      }
    },
    [commitSelection],
  );

  const moveCurrent = useCallback(
    (delta: number, mode: MoveMode) => {
      const next = moveSelection(
        selectionRef.current,
        itemsRef.current,
        delta,
        mode,
      );
      if (next) {
        commitSelection(next);
      }
    },
    [commitSelection],
  );

  const selectAll = useCallback(() => {
    const next = selectAllRows(
      itemsRef.current,
      selectionRef.current.current,
    );
    if (next) {
      commitSelection(next);
    }
  }, [commitSelection]);

  const favorite = useCallback(async (nextFavorite: boolean) => {
    const ids = [...selectionRef.current.selected];
    if (ids.length === 0) {
      return;
    }
    try {
      await api.setFavorite(ids, nextFavorite);
    } catch (error) {
      console.error("无法更新收藏状态", error);
    }
  }, []);

  const removeSelected = useCallback(async () => {
    const selected = [...selectionRef.current.selected];
    const current = selectionRef.current.current;
    const ids = selected.length > 0 ? selected : current ? [current] : [];
    if (ids.length === 0) {
      return;
    }
    const list = itemsRef.current;
    const indices = ids
      .map((id) => list.findIndex((item) => item.id === id))
      .filter((index) => index >= 0);
    pendingFallbackRef.current =
      indices.length > 0 ? Math.min(...indices) : 0;
    try {
      await api.deleteClips(ids);
    } catch (error) {
      pendingFallbackRef.current = null;
      console.error("删除历史失败", error);
    }
  }, []);

  const requestClearTab = useCallback(() => {
    const scope = filterRef.current;
    confirmActionRef.current = () => {
      pendingFallbackRef.current = 0;
      void api.clearHistory(scope).catch((error) => {
        pendingFallbackRef.current = null;
        console.error("清空历史失败", error);
      });
    };
    commitConfirm({
      title: "清空历史",
      body: CLEAR_BODIES[scope],
      confirmLabel: "确定",
      cancelLabel: "取消",
      danger: true,
    });
  }, [commitConfirm]);

  const requestClearNonFavorites = useCallback(() => {
    confirmActionRef.current = () => {
      pendingFallbackRef.current = 0;
      // The backend accepts the extra "non_favorites" scope beyond HistoryFilter.
      const scope = "non_favorites" as HistoryFilter;
      void api.clearHistory(scope).catch((error) => {
        pendingFallbackRef.current = null;
        console.error("清空非收藏历史失败", error);
      });
    };
    commitConfirm({
      title: "清空历史",
      body: "清空所有非收藏历史？此操作无法撤销。",
      confirmLabel: "确定",
      cancelLabel: "取消",
      danger: true,
    });
  }, [commitConfirm]);

  const resolveConfirm = useCallback(
    (accepted: boolean) => {
      const action = confirmActionRef.current;
      confirmActionRef.current = null;
      commitConfirm(null);
      focusSearchRef.current(false);
      if (accepted && action) {
        action();
      }
    },
    [commitConfirm],
  );

  const send = useCallback((explicitIds?: string[]) => {
    const selected = selectionRef.current.selected;
    const ordered = itemsRef.current
      .filter((item) => selected.has(item.id))
      .map((item) => item.id);
    const current = selectionRef.current.current;
    const ids =
      explicitIds && explicitIds.length > 0
        ? explicitIds
        : ordered.length > 0
          ? ordered
          : current
            ? [current]
            : [];
    if (ids.length === 0) {
      return;
    }
    void api.sendClips(ids).catch((error) => {
      console.error("发送失败", error);
    });
  }, []);

  const openSettings = useCallback(() => {
    void api.openSettings().catch((error) => {
      console.error("无法打开设置", error);
    });
  }, []);

  const openViewer = useCallback((id: string) => {
    void api.openImageViewer(id).catch((error) => {
      console.error("无法打开图片查看器", error);
    });
  }, []);

  const hidePanel = useCallback(() => {
    void api.hidePanel().catch((error) => {
      console.error("无法隐藏面板", error);
    });
  }, []);

  const openListMenu = useCallback(
    (item: ClipItem, x: number, y: number) => {
      const previous = selectionRef.current;
      if (!previous.selected.has(item.id)) {
        commitSelection({
          selected: new Set([item.id]),
          current: item.id,
          anchor: item.id,
        });
      }
      commitMenu({ x, y });
    },
    [commitMenu, commitSelection],
  );

  const closeListMenu = useCallback(() => {
    commitMenu(null);
    focusSearchRef.current(false);
  }, [commitMenu]);

  const clearSearchSelection = useCallback(() => {
    const input = inputRef.current;
    if (!input) {
      return;
    }
    const end = input.value.length;
    input.setSelectionRange(end, end);
  }, []);

  const handleKeyDown = usePanelKeyboard({
    platformRef,
    confirmRef,
    menuRef,
    resolveConfirm,
    closeListMenu,
    hidePanel,
    send: () => send(),
    cycleFilter,
    moveCurrent,
    selectAll,
    favorite,
    openSettings,
    requestClearNonFavorites,
    requestClearTab,
    removeSelected,
  });
  handleKeyDownRef.current = handleKeyDown;

  // Bootstrap: platform/theme, initial history, version and capture state.
  useEffect(() => {
    let disposed = false;
    void (async () => {
      try {
        const boot = await api.bootstrap();
        if (disposed) {
          return;
        }
        applyPlatform(boot.platform);
        applyTheme(boot.settings.theme);
        platformRef.current = boot.platform;
        setPlatform(boot.platform);
        setVersion(boot.version);
        setCaptureEnabled(boot.settings.capture_enabled);
        rememberRef.current = boot.settings.remember_selection;
        memorySecondsRef.current = boot.settings.selection_memory_seconds;
        const initialItems = boot.items.slice(0, SEARCH_LIMIT);
        itemsRef.current = initialItems;
        setItems(initialItems);
        setHasHistory(boot.items.length > 0);
        applySelectionReset(initialItems);
        setBootstrapped(true);
        void api.notifyPanelReady().catch((error) => {
          console.error("panel_ready 失败", error);
        });
        focusSearchRef.current(false);
      } catch (error) {
        console.error("无法初始化面板", error);
        if (!disposed) {
          setBootstrapped(true);
        }
      }
    })();
    return () => {
      disposed = true;
    };
  }, [applySelectionReset]);

  // Any search text or tab change re-queries from row 0 and scrolls to the top.
  useEffect(() => {
    if (!bootstrapped) {
      return;
    }
    setResetToken((token) => token + 1);
    void reloadRef.current("reset");
  }, [query, filter, bootstrapped]);

  // Backend events.
  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];
    const add = async (registration: Promise<() => void>) => {
      const unlisten = await registration;
      if (disposed) {
        unlisten();
      } else {
        unlisteners.push(unlisten);
      }
    };

    void add(
      events.clipsChanged(() => {
        commitMenu(null);
        void reloadRef.current("preserve");
      }),
    );
    void add(
      events.status((event) => {
        showStatus(event.message, event.kind, event.timeout_ms ?? 4000);
      }),
    );
    void add(
      events.panelHidden(() => {
        hiddenSnapshotRef.current = rememberRef.current
          ? {
              filter: filterRef.current,
              query: queryRef.current,
              selection: selectionRef.current,
              at: Date.now(),
            }
          : null;
      }),
    );
    void add(
      events.panelShown(() => {
        window.setTimeout(() => focusSearchRef.current(true), 0);
        const snapshot = hiddenSnapshotRef.current;
        hiddenSnapshotRef.current = null;
        const fresh =
          snapshot &&
          Date.now() - snapshot.at <= Math.max(1, memorySecondsRef.current) * 1000;
        if (fresh && snapshot) {
          // Restore type tab, search text and selected ids, then re-query.
          pendingRestoreRef.current = snapshot.selection;
          queryRef.current = snapshot.query;
          filterRef.current = snapshot.filter;
          setQueryValue(snapshot.query);
          setFilterValue(snapshot.filter);
          void reloadRef.current("reset");
        } else {
          pendingRestoreRef.current = null;
          queryRef.current = "";
          filterRef.current = "all";
          setQueryValue("");
          setFilterValue("all");
          void reloadRef.current("reset");
        }
      }),
    );
    void add(
      events.captureState((enabled) => {
        setCaptureEnabled(enabled);
      }),
    );
    void add(
      events.settingsChanged((next) => {
        applyTheme(next.theme);
        setCaptureEnabled(next.capture_enabled);
        rememberRef.current = next.remember_selection;
        memorySecondsRef.current = next.selection_memory_seconds;
      }),
    );

    const onFocusRequest = () => {
      focusSearchRef.current(true);
    };
    window.addEventListener("clipsoon-focus-search", onFocusRequest);
    window.addEventListener("focus", onFocusRequest);

    return () => {
      disposed = true;
      unlisteners.forEach((unlisten) => unlisten());
      window.removeEventListener("clipsoon-focus-search", onFocusRequest);
      window.removeEventListener("focus", onFocusRequest);
    };
  }, [commitMenu, showStatus]);

  // Focus the search field as soon as the panel document is ready.
  useEffect(() => {
    focusSearch(false);
  }, [focusSearch]);

  // Keep the search field focused after clicks on non-focusable surfaces, but
  // leave the preview text alone so it stays selectable (ui-spec §7.1).
  useEffect(() => {
    const onMouseDown = (event: MouseEvent) => {
      const target = event.target as HTMLElement | null;
      if (!target) {
        return;
      }
      if (
        target.closest("input, textarea, .text-preview, .cs-menu, .panel-modal")
      ) {
        return;
      }
      window.setTimeout(() => focusSearchRef.current(false), 0);
    };
    document.addEventListener("mousedown", onMouseDown);
    return () => document.removeEventListener("mousedown", onMouseDown);
  }, []);

  // Fallback when focus drifted to the document body (e.g. preview selection).
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (
        target &&
        target.closest("input, textarea, select, [contenteditable='true']")
      ) {
        return;
      }
      if (target && target.closest(".panel-window")) {
        return;
      }
      handleKeyDownRef.current(event);
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, []);

  useEffect(() => {
    return () => {
      if (statusTimerRef.current !== null) {
        window.clearTimeout(statusTimerRef.current);
      }
    };
  }, []);

  const selectedItems = items.filter((item) => selection.selected.has(item.id));

  return {
    items,
    query,
    filter,
    selectedIds: selection.selected,
    currentId: selection.current,
    selectedItems,
    status,
    captureEnabled,
    version,
    platform,
    hasHistory,
    loading,
    resetToken,
    confirm,
    menu,
    inputRef,
    setQuery,
    setFilter,
    cycleFilter,
    selectItem,
    moveCurrent,
    selectAll,
    handleKeyDown,
    focusSearch,
    clearSearchSelection,
    favorite,
    removeSelected,
    requestClearTab,
    requestClearNonFavorites,
    resolveConfirm,
    send,
    openSettings,
    openViewer,
    hidePanel,
    openListMenu,
    closeListMenu,
  };
}

export type PanelModel = ReturnType<typeof usePanel>;
