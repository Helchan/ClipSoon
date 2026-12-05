/**
 * Hotkey string helpers.
 *
 * Persisted format (see src-tauri/src/settings.rs):
 *   double:<ctrl|shift|alt|meta>  |  combo:<modifier>+…+<key>
 */

export type ComboCapture =
  | { kind: "combo"; value: string }
  | { kind: "incomplete" }
  | { kind: "invalid" }
  | { kind: "cancel" };

export interface SelectOption<T extends string> {
  value: T;
  label: string;
}

/** macOS choices from ui-spec §9.3 / acceptance SET-13. */
export const HOTKEY_MODE_OPTIONS: readonly SelectOption<string>[] = [
  { value: "double:ctrl", label: "双击 Ctrl" },
  { value: "double:shift", label: "双击 Shift" },
  { value: "double:alt", label: "双击 Alt / Option" },
  { value: "double:meta", label: "双击 Command / Win" },
  { value: "custom", label: "自定义组合键" },
];

const MODIFIER_KEYS = new Set(["Control", "Shift", "Alt", "Meta", "AltGraph", "CapsLock"]);

export function isComboHotkey(value: string): boolean {
  return value.startsWith("combo:");
}

/** `combo:ctrl+shift+space` → `Ctrl + Shift + Space` (mirrors the Rust label). */
export function comboLabel(value: string): string {
  if (value.startsWith("double:")) return doubleLabel(value.slice(7));
  if (!value.startsWith("combo:")) return value;
  return value
    .slice(6)
    .split("+")
    .filter(Boolean)
    .map(partLabel)
    .join(" + ");
}

function partLabel(part: string): string {
  switch (part) {
    case "ctrl":
      return "Ctrl";
    case "shift":
      return "Shift";
    case "alt":
      return "Alt";
    case "meta":
      return "Meta";
    case "space":
      return "Space";
    case "plus":
      return "+";
    case "enter":
      return "Enter";
    case "tab":
      return "Tab";
    default:
      return part.charAt(0).toUpperCase() + part.slice(1);
  }
}

function doubleLabel(modifier: string): string {
  switch (modifier) {
    case "ctrl":
      return "双击 Ctrl";
    case "shift":
      return "双击 Shift";
    case "alt":
      return "双击 Option";
    case "meta":
      return "双击 Command";
    default:
      return modifier ? `双击 ${modifier}` : "双击 Ctrl";
  }
}

/**
 * Turn a keydown into a persisted combo string.
 * Mirrors `valid_hotkey`: at least one modifier plus one ordinary key.
 */
export function captureCombo(event: KeyboardEvent): ComboCapture {
  if (event.key === "Escape") return { kind: "cancel" };
  if (MODIFIER_KEYS.has(event.key) || event.key === "Tab") return { kind: "incomplete" };

  const key = keyName(event);
  if (!key) return { kind: "invalid" };

  const modifiers: string[] = [];
  if (event.ctrlKey) modifiers.push("ctrl");
  if (event.shiftKey) modifiers.push("shift");
  if (event.altKey) modifiers.push("alt");
  if (event.metaKey) modifiers.push("meta");

  // Shift is only there to type "+", it must not become part of the combo.
  const effective = key === "plus" ? modifiers.filter((modifier) => modifier !== "shift") : modifiers;
  if (effective.length === 0) return { kind: "invalid" };

  return { kind: "combo", value: `combo:${[...effective, key].join("+")}` };
}

function keyName(event: KeyboardEvent): string | null {
  const code = event.code;
  if (/^Key[A-Z]$/.test(code)) return code.slice(3).toLowerCase();
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1[0-2])$/.test(code)) return code.toLowerCase();
  if (code === "Space") return "space";
  if (code === "Enter" || code === "NumpadEnter") return "enter";
  if (code === "NumpadAdd") return "plus";
  if (code === "Equal" && event.shiftKey) return "plus";
  if (code.startsWith("Arrow") || code === "Home" || code === "End" || code === "PageUp" || code === "PageDown") {
    return code.toLowerCase();
  }

  const key = event.key;
  if (key === "+") return "plus";
  if (key === " ") return "space";
  if (/^[a-zA-Z0-9]$/.test(key)) return key.toLowerCase();
  return null;
}
