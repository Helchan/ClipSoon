import { useCallback, useEffect, useRef, useState } from "react";
import { api, events } from "../api";
import { applyPlatform, applyTheme } from "../theme";
import type {
  AccessibilityStatus,
  HistoryFilter,
  PlatformName,
  Settings as SettingsValues,
  SettingsPatch,
  SettingsSnapshot,
  ThemeName,
} from "../types";
import {
  Button,
  Checkbox,
  Dialog,
  Form,
  FormRow,
  HotkeyRecorder,
  NumberField,
  Section,
  Select,
} from "./controls";
import { HOTKEY_MODE_OPTIONS, isComboHotkey, type SelectOption } from "./hotkey";
import "./settings.css";

const THEME_OPTIONS: readonly SelectOption<ThemeName>[] = [
  { value: "frosted", label: "磨砂" },
  { value: "light", label: "浅色" },
  { value: "dark", label: "深色" },
];

const DEFAULT_COMBO = "combo:ctrl+shift+space";

type SettingsKey = keyof SettingsValues;

type DialogState = { kind: "clear-history" } | { kind: "invalid-hotkey" };

function formatError(raw: unknown): string {
  if (raw instanceof Error) return raw.message;
  if (typeof raw === "string") return raw;
  return String(raw);
}

/**
 * Settings window (ui-spec §9). Every edit is persisted immediately through
 * `api.updateSettings`; there is no apply step. Reads the fixed IPC contract in
 * `src/api.ts` only.
 */
export default function Settings() {
  const [snapshot, setSnapshot] = useState<SettingsSnapshot | null>(null);
  const [values, setValues] = useState<SettingsValues | null>(null);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [dialog, setDialog] = useState<DialogState | null>(null);
  const [accessibility, setAccessibility] = useState<AccessibilityStatus | null>(null);
  const [authorizationAttempted, setAuthorizationAttempted] = useState(false);
  const [openingAccessibility, setOpeningAccessibility] = useState(false);

  const valuesRef = useRef<SettingsValues | null>(null);
  const dialogRef = useRef<DialogState | null>(null);
  const pendingKeys = useRef<Set<SettingsKey>>(new Set());
  const queueRef = useRef<Promise<void>>(Promise.resolve());
  const lastComboRef = useRef(DEFAULT_COMBO);
  const permissionCheck = useRef(0);

  useEffect(() => {
    dialogRef.current = dialog;
  }, [dialog]);

  const commit = useCallback((next: SettingsValues) => {
    valuesRef.current = next;
    setValues(next);
    applyTheme(next.theme);
    setError("");
  }, []);

  /** A server response must not clobber edits whose own save is still in flight. */
  const mergePending = useCallback((next: SettingsValues): SettingsValues => {
    const current = valuesRef.current;
    if (!current || pendingKeys.current.size === 0) return next;
    const merged: SettingsValues = { ...next };
    const record = merged as unknown as Record<string, unknown>;
    for (const key of pendingKeys.current) record[key] = current[key];
    return merged;
  }, []);

  const refreshAccessibility = useCallback(() => {
    const check = ++permissionCheck.current;
    void api
      .recheckAccessibility()
      .then((status) => {
        if (check !== permissionCheck.current) return;
        setAccessibility(status);
        if (status.trusted) setAuthorizationAttempted(false);
      })
      .catch((raw: unknown) => {
        if (check === permissionCheck.current) {
          setError(`无法检查辅助功能权限：${formatError(raw)}`);
        }
      });
  }, []);

  /* -------------------------------------------------------------- bootstrap */

  useEffect(() => {
    let cancelled = false;
    const unlisteners: Array<() => void> = [];
    void (async () => {
      try {
        const snap = await api.settingsSnapshot();
        if (cancelled) return;
        applyPlatform(snap.platform);
        applyTheme(snap.settings.theme);
        setSnapshot(snap);
        commit(snap.settings);
        let savedHotkey = snap.settings.hotkey;
        const unlisten = await events.settingsChanged((next) => {
          if (cancelled) return;
          applyTheme(next.theme);
          commit(mergePending(next));
          if (snap.platform === "macos" && savedHotkey !== next.hotkey) {
            savedHotkey = next.hotkey;
            refreshAccessibility();
          }
        });
        if (cancelled) unlisten();
        else unlisteners.push(unlisten);
      } catch (raw) {
        if (!cancelled) setError(`无法加载设置：${formatError(raw)}`);
      }
    })();
    return () => {
      cancelled = true;
      for (const unlisten of unlisteners) unlisten();
    };
  }, [commit, mergePending, refreshAccessibility]);

  useEffect(() => {
    if (snapshot?.platform !== "macos") return;
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void events
      .settingsFocusChanged((focused) => {
        if (!cancelled && focused) refreshAccessibility();
      })
      .then((stop) => {
        if (cancelled) stop();
        else unlisten = stop;
      })
      .catch((raw: unknown) => {
        if (!cancelled) setError(`无法监听设置窗口焦点：${formatError(raw)}`);
      });
    refreshAccessibility();
    return () => {
      cancelled = true;
      permissionCheck.current++;
      unlisten?.();
    };
  }, [snapshot?.platform, refreshAccessibility]);

  /* ------------------------------------------------------------- persistence */

  const persist = useCallback(
    (patch: SettingsPatch) => {
      const current = valuesRef.current;
      if (!current) return;
      const keys = Object.keys(patch) as SettingsKey[];
      const previous = new Map<SettingsKey, unknown>();
      for (const key of keys) {
        previous.set(key, current[key]);
        pendingKeys.current.add(key);
      }
      commit({ ...current, ...patch });
      setNotice("");

      queueRef.current = queueRef.current.then(async () => {
        try {
          const saved = await api.updateSettings(patch);
          for (const key of keys) pendingKeys.current.delete(key);
          commit(mergePending(saved));
        } catch (raw) {
          for (const key of keys) pendingKeys.current.delete(key);
          const base = valuesRef.current ?? current;
          const rolled: SettingsValues = { ...base };
          const record = rolled as unknown as Record<string, unknown>;
          for (const key of keys) record[key] = previous.get(key);
          commit(rolled);
          setError(`无法保存设置：${formatError(raw)}`);
        }
      });
    },
    [commit, mergePending],
  );

  const close = useCallback(() => {
    void api.closeSettings().catch(() => undefined);
  }, []);

  const reset = useCallback(() => {
    setNotice("");
    setError("");
    queueRef.current = queueRef.current.then(async () => {
      try {
        const next = await api.resetSettings();
        pendingKeys.current.clear();
        commit(next);
        setNotice("已恢复默认设置");
      } catch (raw) {
        setError(`无法保存设置：${formatError(raw)}`);
      }
    });
  }, [commit]);

  /* ------------------------------------------------------------ close paths */

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (dialogRef.current) {
        event.preventDefault();
        setDialog(null);
        return;
      }
      event.preventDefault();
      close();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [close]);

  useEffect(() => {
    if (!values) return;
    if (isComboHotkey(values.hotkey)) lastComboRef.current = values.hotkey;
  }, [values]);

  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(""), 4000);
    return () => window.clearTimeout(timer);
  }, [notice]);

  /* ---------------------------------------------------------------- actions */

  const platform: PlatformName = snapshot?.platform ?? "macos";
  const macOS = platform === "macos";
  const windows = platform === "windows";
  const folderLabel = macOS
    ? "在 Finder 中打开"
    : windows
      ? "在资源管理器中打开"
      : "打开数据目录";

  const customMode = values ? isComboHotkey(values.hotkey) : false;
  const doubleTap = values?.hotkey.startsWith("double:") ?? false;
  const showAccessibility = macOS && (doubleTap || values?.paste_after_selection);
  const accessibilityTrusted = accessibility?.trusted ?? snapshot?.accessibility_trusted;
  const restartRequired = doubleTap && accessibility?.restart_required;

  const handleModeChange = useCallback(
    (next: string) => {
      persist({ hotkey: next === "custom" ? lastComboRef.current : next });
    },
    [persist],
  );

  const saveHotkey = useCallback(
    (hotkey: string) => {
      persist({ hotkey });
    },
    [persist],
  );

  const invalidHotkey = useCallback(() => {
    setDialog({ kind: "invalid-hotkey" });
  }, []);

  const openAccessibility = useCallback(() => {
    setError("");
    setOpeningAccessibility(true);
    void api
      .requestAccessibility(authorizationAttempted)
      .then((alreadyTrusted) => {
        if (!alreadyTrusted) setAuthorizationAttempted(true);
        refreshAccessibility();
      })
      .catch((raw: unknown) => setError(formatError(raw)))
      .finally(() => setOpeningAccessibility(false));
  }, [authorizationAttempted, refreshAccessibility]);

  const restartApp = useCallback(() => {
    api
      .restartApp()
      .catch((raw: unknown) => setError(`无法重启 ClipSoon：${formatError(raw)}`));
  }, []);

  const openDataDir = useCallback(() => {
    api
      .closeSettings()
      .catch(() => undefined)
      .then(() => api.openDataDir())
      .catch((raw: unknown) => setError(`无法打开数据目录：${formatError(raw)}`));
  }, []);

  const confirmClearHistory = useCallback(() => {
    setDialog(null);
    // The Rust side accepts `non_favorites`; the shared type predates it.
    api
      .clearHistory("non_favorites" as HistoryFilter)
      .then((count: number) => setNotice(`已清空 ${count} 条非收藏历史`))
      .catch((raw: unknown) => setError(`无法清除历史：${formatError(raw)}`));
  }, []);

  /* ----------------------------------------------------------------- render */

  return (
    <div className="settings-root">
      <div className="frosted-shell settings-shell">
        <div className="settings-frame">
          <header className="set-header">
            <h1 className="set-title">ClipSoon 设置</h1>
          </header>

          <div className="set-body styled-scroll">
            {values ? (
              <>
                <Section title="快捷键">
                  <Form>
                    {macOS ? (
                      <>
                        <FormRow label="呼出方式">
                          <Select
                            value={customMode ? "custom" : values.hotkey}
                            options={HOTKEY_MODE_OPTIONS}
                            onChange={handleModeChange}
                            ariaLabel="呼出方式"
                          />
                        </FormRow>
                        <FormRow label="自定义组合键">
                          <HotkeyRecorder
                            value={values.hotkey}
                            disabled={!customMode}
                            disabledHint="选择「自定义组合键」后可录制"
                            ariaLabel="自定义组合键"
                            onCommit={saveHotkey}
                            onInvalid={invalidHotkey}
                          />
                        </FormRow>
                        <FormRow label="双击间隔">
                          <NumberField
                            value={values.double_tap_interval_ms}
                            min={180}
                            max={900}
                            suffix="ms"
                            ariaLabel="双击间隔"
                            onCommit={(value) => persist({ double_tap_interval_ms: value })}
                          />
                        </FormRow>
                      </>
                    ) : (
                      <FormRow label="快捷键">
                        <HotkeyRecorder
                          value={values.hotkey}
                          ariaLabel="快捷键"
                          onCommit={saveHotkey}
                          onInvalid={invalidHotkey}
                        />
                      </FormRow>
                    )}
                  </Form>
                </Section>

                <Section title="历史与行为">
                  <Form>
                    <FormRow label="历史容量">
                      <NumberField
                        value={values.max_history_items}
                        min={50}
                        max={10000}
                        suffix="条"
                        ariaLabel="历史容量"
                        onCommit={(value) => persist({ max_history_items: value })}
                      />
                    </FormRow>
                    <FormRow label="保留时间">
                      <NumberField
                        value={values.retention_days}
                        min={0}
                        max={3650}
                        suffix="天（0 = 永久）"
                        ariaLabel="保留时间"
                        onCommit={(value) => persist({ retention_days: value })}
                      />
                    </FormRow>
                    <FormRow label="恢复等待">
                      <NumberField
                        value={values.paste_delay_ms}
                        min={60}
                        max={2000}
                        suffix="ms"
                        ariaLabel="粘贴延迟"
                        onCommit={(value) => persist({ paste_delay_ms: value })}
                      />
                      <span className="set-inline-label">图片批量间隔</span>
                      <NumberField
                        value={values.image_batch_interval_ms}
                        min={20}
                        max={1000}
                        suffix="ms"
                        ariaLabel="图片批量发送间隔"
                        title="连续发送多张图片时，每张粘贴触发后的等待时间"
                        onCommit={(value) => persist({ image_batch_interval_ms: value })}
                      />
                    </FormRow>
                    <FormRow label="主题">
                      <Select
                        value={values.theme}
                        options={THEME_OPTIONS}
                        onChange={(theme) => persist({ theme })}
                        ariaLabel="主题"
                      />
                    </FormRow>
                    <FormRow label="记忆时长">
                      <NumberField
                        value={values.selection_memory_seconds}
                        min={1}
                        max={300}
                        suffix="秒"
                        ariaLabel="记忆时长"
                        disabled={!values.remember_selection}
                        onCommit={(value) => persist({ selection_memory_seconds: value })}
                      />
                    </FormRow>
                  </Form>
                  <div className="set-check-grid">
                    <Checkbox
                      label="记录新的剪贴板内容"
                      checked={values.capture_enabled}
                      onChange={(checked) => persist({ capture_enabled: checked })}
                    />
                    <Checkbox
                      label="选择后自动粘贴到原应用"
                      checked={values.paste_after_selection}
                      onChange={(checked) => persist({ paste_after_selection: checked })}
                    />
                    <Checkbox
                      label="面板失去焦点时自动隐藏"
                      checked={values.hide_on_deactivate}
                      onChange={(checked) => persist({ hide_on_deactivate: checked })}
                    />
                    <Checkbox
                      label="记住上次状态"
                      checked={values.remember_selection}
                      onChange={(checked) => persist({ remember_selection: checked })}
                    />
                    <Checkbox
                      label="登录时自动启动"
                      ariaLabel="登录时自动启动 ClipSoon"
                      title="登录时自动启动 ClipSoon"
                      checked={values.launch_at_login}
                      onChange={(checked) => persist({ launch_at_login: checked })}
                    />
                  </div>
                </Section>

                {windows ? (
                  <Section title="剪贴板兼容">
                    <div className="set-check-grid set-check-grid--single">
                      <Checkbox
                        label="目标应用纯文本兼容"
                        checked={values.plain_text_compat_enabled}
                        onChange={(checked) => persist({ plain_text_compat_enabled: checked })}
                      />
                    </div>
                    <p className="set-help">
                      切换到指定应用时，将当前文本剪贴板转换为纯文本；不会自动粘贴。
                    </p>
                  </Section>
                ) : null}

                {showAccessibility ? (
                  <div className="set-accessibility">
                    <span role="status">
                      {accessibilityTrusted ? "辅助功能已授权" : "辅助功能未授权"}
                    </span>
                    {!accessibilityTrusted ? (
                      <Button
                        variant="link"
                        onClick={openAccessibility}
                        disabled={openingAccessibility}
                        title={
                          authorizationAttempted
                            ? "清除 ClipSoon 的旧授权记录并重新打开辅助功能设置"
                            : "前往系统设置，在辅助功能中允许 ClipSoon"
                        }
                      >
                        {authorizationAttempted ? "重新授权" : "去授权"}
                      </Button>
                    ) : restartRequired ? (
                      <Button variant="link" onClick={restartApp} title="重启后启用双击修饰键">
                        重启 ClipSoon
                      </Button>
                    ) : null}
                  </div>
                ) : null}

                {windows ? (
                  <div className="set-platform-note">
                    <span className="set-platform-note-text">
                      Windows 使用系统注册的组合快捷键，不使用双击修饰键监听。向管理员身份运行的应用自动粘贴时，ClipSoon
                      也需要以管理员身份运行。
                    </span>
                  </div>
                ) : null}

                <Section title="数据管理">
                  <p className="set-help">历史数据仅保存在本机；清除操作不会影响已收藏条目。</p>
                  <div className="set-button-row">
                    <Button onClick={() => setDialog({ kind: "clear-history" })}>
                      清除非收藏历史
                    </Button>
                    <Button onClick={openDataDir}>{folderLabel}</Button>
                  </div>
                </Section>
              </>
            ) : (
              <div className="set-loading">{error || "正在加载设置…"}</div>
            )}
          </div>

          <footer className="set-footer">
            <span className={`set-footer-message${error ? " is-error" : ""}`}>
              {error || notice}
            </span>
            <div className="set-footer-actions">
              <Button onClick={close} ariaLabel="关闭设置" title="关闭设置">
                关闭
              </Button>
              <Button onClick={reset} title="恢复默认设置">
                重置
              </Button>
            </div>
          </footer>
        </div>
      </div>

      {dialog?.kind === "clear-history" ? (
        <Dialog
          title="清除历史"
          message="清除所有非收藏历史？此操作无法撤销。"
          confirmLabel="清除历史"
          cancelLabel="取消"
          danger
          onConfirm={confirmClearHistory}
          onCancel={() => setDialog(null)}
        />
      ) : null}

      {dialog?.kind === "invalid-hotkey" ? (
        <Dialog
          title="快捷键无效"
          message="组合键必须包含 Ctrl/Shift/Alt/Command 和一个普通键。"
          confirmLabel="知道了"
          onConfirm={() => setDialog(null)}
          onCancel={() => setDialog(null)}
        />
      ) : null}
    </div>
  );
}
