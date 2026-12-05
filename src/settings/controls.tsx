import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, ReactNode } from "react";
import { createPortal } from "react-dom";
import type { SelectOption } from "./hotkey";
import { api } from "../api";
import { captureCombo, comboLabel } from "./hotkey";

/* ------------------------------------------------------------------ layout */

export function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="set-section">
      <h2 className="set-section-title">{title}</h2>
      {children}
    </section>
  );
}

/** Two-column form grid (labels / values), matching ui-spec §9.2. */
export function Form({ children }: { children: ReactNode }) {
  return <div className="set-form">{children}</div>;
}

export function FormRow({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="set-row">
      <div className="set-label">{label}</div>
      <div className="set-value">{children}</div>
    </div>
  );
}

/* ------------------------------------------------------------------ button */

type ButtonVariant = "default" | "primary" | "danger" | "link";

interface ButtonProps {
  children: ReactNode;
  onClick: () => void;
  variant?: ButtonVariant;
  disabled?: boolean;
  title?: string;
  ariaLabel?: string;
  autoFocus?: boolean;
}

export function Button({
  children,
  onClick,
  variant = "default",
  disabled,
  title,
  ariaLabel,
  autoFocus,
}: ButtonProps) {
  const variantClass = variant === "default" ? "" : ` set-button--${variant}`;
  return (
    <button
      type="button"
      className={`set-button${variantClass}`}
      onClick={onClick}
      disabled={disabled}
      title={title}
      aria-label={ariaLabel}
      autoFocus={autoFocus}
    >
      {children}
    </button>
  );
}

/* ------------------------------------------------------------------ number */

interface NumberFieldProps {
  value: number;
  min: number;
  max: number;
  suffix: string;
  ariaLabel: string;
  disabled?: boolean;
  title?: string;
  onCommit: (value: number) => void;
}

function clampNumber(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/**
 * Spin-box equivalent without native steppers (ui-spec §9.3). In-range values
 * are persisted as they are typed (no apply step); out-of-range drafts are
 * clamped when the field loses focus or Enter is pressed.
 */
export function NumberField({
  value,
  min,
  max,
  suffix,
  ariaLabel,
  disabled,
  title,
  onCommit,
}: NumberFieldProps) {
  const [draft, setDraft] = useState(String(value));
  const valueRef = useRef(value);

  useEffect(() => {
    valueRef.current = value;
    setDraft(String(value));
  }, [value]);

  const commit = () => {
    const parsed = Number.parseInt(draft.trim(), 10);
    const next = Number.isFinite(parsed) ? clampNumber(parsed, min, max) : valueRef.current;
    setDraft(String(next));
    if (next !== valueRef.current) onCommit(next);
  };

  return (
    <label className={`set-field${disabled ? " is-disabled" : ""}`} title={title}>
      <input
        className="set-number"
        type="text"
        inputMode="numeric"
        value={draft}
        disabled={disabled}
        aria-label={ariaLabel}
        onChange={(event) => {
          const next = event.target.value;
          if (!/^\d*$/.test(next)) return;
          setDraft(next);
          const parsed = Number.parseInt(next, 10);
          if (Number.isFinite(parsed) && parsed >= min && parsed <= max && parsed !== valueRef.current) {
            onCommit(parsed);
          }
        }}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") event.currentTarget.blur();
        }}
      />
      <span className="set-suffix">{suffix}</span>
    </label>
  );
}

/* ------------------------------------------------------------------ select */

interface SelectProps<T extends string> {
  value: T;
  options: readonly SelectOption<T>[];
  onChange: (value: T) => void;
  ariaLabel: string;
  disabled?: boolean;
}

interface PopupBox {
  left: number;
  top: number;
  width: number;
}

export function Select<T extends string>({
  value,
  options,
  onChange,
  ariaLabel,
  disabled,
}: SelectProps<T>) {
  const [open, setOpen] = useState(false);
  const [box, setBox] = useState<PopupBox | null>(null);
  const [activeIndex, setActiveIndex] = useState(0);
  const openRef = useRef(false);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const popupRef = useRef<HTMLDivElement | null>(null);

  const selectedIndex = options.findIndex((option) => option.value === value);
  const selected = selectedIndex >= 0 ? options[selectedIndex] : undefined;

  /** Escape must be consumed even in the same tick the popup was opened. */
  const setOpenState = (next: boolean) => {
    openRef.current = next;
    setOpen(next);
  };

  useLayoutEffect(() => {
    if (!open) return;
    const trigger = triggerRef.current;
    if (!trigger) return;
    const rect = trigger.getBoundingClientRect();
    const estimated = Math.min(options.length * 28 + 8, 280);
    let top = rect.bottom + 4;
    if (top + estimated > window.innerHeight - 8) {
      top = Math.max(8, rect.top - estimated - 4);
    }
    setBox({ left: rect.left, top, width: rect.width });
    setActiveIndex(selectedIndex >= 0 ? selectedIndex : 0);
  }, [open, options.length, selectedIndex]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (!target) return;
      if (triggerRef.current?.contains(target)) return;
      if (popupRef.current?.contains(target)) return;
      setOpenState(false);
    };
    const onDismiss = () => setOpenState(false);
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("resize", onDismiss);
    document.addEventListener("scroll", onDismiss, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("resize", onDismiss);
      document.removeEventListener("scroll", onDismiss, true);
    };
  }, [open]);

  const choose = (option: SelectOption<T>) => {
    setOpenState(false);
    onChange(option.value);
    triggerRef.current?.focus();
  };

  const onKeyDown = (event: ReactKeyboardEvent<HTMLButtonElement>) => {
    if (disabled) return;
    if (event.key === "Escape") {
      if (openRef.current) {
        event.preventDefault();
        event.stopPropagation();
        setOpenState(false);
      }
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      event.stopPropagation();
      if (!openRef.current) {
        setOpenState(true);
        return;
      }
      const delta = event.key === "ArrowDown" ? 1 : -1;
      setActiveIndex((index) => (index + delta + options.length) % options.length);
      return;
    }
    if (event.key === "Enter" || event.key === " ") {
      if (!openRef.current) {
        event.preventDefault();
        setOpenState(true);
        return;
      }
      event.preventDefault();
      const option = options[activeIndex] ?? options[0];
      if (option) choose(option);
    }
  };

  return (
    <div className="set-select">
      <button
        ref={triggerRef}
        type="button"
        className="set-select-trigger"
        onClick={() => setOpenState(!openRef.current)}
        onKeyDown={onKeyDown}
        disabled={disabled}
        aria-label={ariaLabel}
        aria-haspopup="listbox"
        aria-expanded={open}
      >
        <span className="set-select-value">{selected?.label ?? value}</span>
        <span className="set-select-arrow" aria-hidden="true" />
      </button>
      {open && box
        ? createPortal(
            <div
              ref={popupRef}
              className="set-popup"
              role="listbox"
              aria-label={ariaLabel}
              style={{ left: box.left, top: box.top, width: box.width }}
            >
              <div className="set-popup-inner">
                {options.map((option, index) => {
                  const isSelected = option.value === value;
                  return (
                    <div
                      key={option.value}
                      role="option"
                      aria-selected={isSelected}
                      className={`set-popup-item${isSelected ? " is-selected" : ""}${
                        index === activeIndex ? " is-active" : ""
                      }`}
                      onMouseEnter={() => setActiveIndex(index)}
                      onMouseDown={(event) => event.preventDefault()}
                      onClick={() => choose(option)}
                    >
                      {option.label}
                    </div>
                  );
                })}
              </div>
            </div>,
            document.body,
          )
        : null}
    </div>
  );
}

/* ---------------------------------------------------------------- checkbox */

interface CheckboxProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  disabled?: boolean;
  title?: string;
  ariaLabel?: string;
}

export function Checkbox({ checked, onChange, label, disabled, title, ariaLabel }: CheckboxProps) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked}
      aria-label={ariaLabel ?? label}
      className={`set-check${checked ? " is-checked" : ""}`}
      onClick={() => onChange(!checked)}
      disabled={disabled}
      title={title ?? label}
    >
      <span className="set-check-box" aria-hidden="true" />
      <span className="set-check-label">{label}</span>
    </button>
  );
}

/* ---------------------------------------------------------------- recorder */

interface HotkeyRecorderProps {
  value: string;
  ariaLabel: string;
  disabled?: boolean;
  disabledHint?: string;
  onCommit: (combo: string) => void;
  onInvalid: () => void;
}

/**
 * Key-sequence recorder.
 *
 * macOS WebKit does not move DOM focus to a `<button>` on click (that is a
 * Windows/Chrome behaviour), so keydown must be captured on the window while
 * recording instead of relying on the button being focused.
 */
export function HotkeyRecorder({
  value,
  ariaLabel,
  disabled,
  disabledHint,
  onCommit,
  onInvalid,
}: HotkeyRecorderProps) {
  const [recording, setRecording] = useState(false);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const label = recording ? "请按下组合键…" : disabled && disabledHint ? disabledHint : comboLabel(value);

  useEffect(() => {
    if (!recording) {
      return;
    }
    buttonRef.current?.focus();
    const finish = () => setRecording(false);
    // Losing key-window status must end recording; otherwise the label keeps
    // saying "请按下组合键…" while keystrokes go to another app.
    window.addEventListener("blur", finish);

    const onKeyDown = (event: KeyboardEvent) => {
      const result = captureCombo(event);
      if (result.kind === "incomplete") {
        // Only modifiers held so far: wait for the real key.
        event.preventDefault();
        event.stopPropagation();
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      finish();
      if (result.kind === "invalid") {
        onInvalid();
      } else if (result.kind === "cancel") {
        // Esc cancels recording without closing the settings window.
      } else {
        onCommit(result.value);
      }
    };
    const onPointerDown = (event: PointerEvent) => {
      if (!buttonRef.current?.contains(event.target as Node)) {
        finish();
      }
    };

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("blur", finish);
    };
  }, [recording, onCommit, onInvalid]);

  return (
    <button
      ref={buttonRef}
      type="button"
      className={`set-field set-recorder${recording ? " is-recording" : ""}${
        disabled ? " is-disabled" : ""
      }`}
      onClick={() => {
        // A repeat click must restart recording instead of toggling it off.
        void api.focusSettingsWindow().catch(() => undefined);
        setRecording(true);
      }}
      onBlur={() => setRecording(false)}
      disabled={disabled}
      aria-label={ariaLabel}
      title={disabled ? disabledHint : "点击后按下新的组合键"}
    >
      <span className="set-recorder-label">{label}</span>
    </button>
  );
}

/* ------------------------------------------------------------------ dialog */

interface DialogProps {
  title: string;
  message: string;
  confirmLabel: string;
  cancelLabel?: string;
  danger?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

/** In-app confirmation card (ui-spec §11), not a native modal. */
export function Dialog({
  title,
  message,
  confirmLabel,
  cancelLabel,
  danger,
  onConfirm,
  onCancel,
}: DialogProps) {
  return createPortal(
    <div className="set-dialog-backdrop">
      <div className="set-dialog" role="dialog" aria-modal="true" aria-label={title}>
        <h2 className="set-dialog-title">{title}</h2>
        <p className="set-dialog-body">{message}</p>
        <div className="set-dialog-actions">
          {cancelLabel ? (
            <Button onClick={onCancel} autoFocus>
              {cancelLabel}
            </Button>
          ) : null}
          <Button onClick={onConfirm} variant={danger ? "danger" : "primary"} autoFocus={!cancelLabel}>
            {confirmLabel}
          </Button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
