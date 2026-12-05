/** Self-drawn context menu used by the list and the text preview (ui-spec §8). */

import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";

export type MenuEntry =
  | { kind: "separator"; key: string }
  | {
      kind: "item";
      key: string;
      label: string;
      shortcut?: string;
      icon?: ReactNode;
      disabled?: boolean;
    };

interface ContextMenuProps {
  x: number;
  y: number;
  entries: MenuEntry[];
  onSelect: (key: string) => void;
  onClose: () => void;
  /** Preview menu: no icon column and no shortcut column (§8.5). */
  compact?: boolean;
}

export function ContextMenu({
  x,
  y,
  entries,
  onSelect,
  onClose,
  compact = false,
}: ContextMenuProps) {
  const menuRef = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState<{ left: number; top: number } | null>(
    null,
  );
  const layoutKey = entries
    .map((entry) =>
      entry.kind === "item"
        ? `${entry.key}:${entry.label}:${entry.shortcut ?? ""}`
        : entry.key,
    )
    .join("|");

  useLayoutEffect(() => {
    const node = menuRef.current;
    if (!node) {
      return;
    }
    const rect = node.getBoundingClientRect();
    const left = Math.max(
      4,
      Math.min(x, window.innerWidth - rect.width - 4),
    );
    const top = Math.max(
      4,
      Math.min(y, window.innerHeight - rect.height - 4),
    );
    setPosition({ left, top });
  }, [x, y, compact, layoutKey]);

  useEffect(() => {
    const inside = (target: EventTarget | null) =>
      target instanceof Node && menuRef.current?.contains(target) === true;

    const onPointerDown = (event: MouseEvent) => {
      if (!inside(event.target)) {
        onClose();
      }
    };
    const onContextMenu = (event: MouseEvent) => {
      if (!inside(event.target)) {
        onClose();
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }
    };
    const onScroll = () => onClose();

    document.addEventListener("mousedown", onPointerDown, true);
    document.addEventListener("contextmenu", onContextMenu, true);
    document.addEventListener("keydown", onKeyDown, true);
    document.addEventListener("scroll", onScroll, true);
    window.addEventListener("blur", onClose);
    window.addEventListener("resize", onClose);
    return () => {
      document.removeEventListener("mousedown", onPointerDown, true);
      document.removeEventListener("contextmenu", onContextMenu, true);
      document.removeEventListener("keydown", onKeyDown, true);
      document.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("blur", onClose);
      window.removeEventListener("resize", onClose);
    };
  }, [onClose]);

  const handleSelect = (entry: MenuEntry) => {
    if (entry.kind !== "item" || entry.disabled) {
      return;
    }
    onSelect(entry.key);
    onClose();
  };

  return (
    <div
      ref={menuRef}
      className={`cs-menu${compact ? " is-compact" : ""}`}
      style={{
        left: position?.left ?? x,
        top: position?.top ?? y,
        visibility: position ? "visible" : "hidden",
      }}
      role="menu"
      onContextMenu={(event) => event.preventDefault()}
    >
      {entries.map((entry) =>
        entry.kind === "separator" ? (
          <div key={entry.key} className="cs-menu-separator" role="separator" />
        ) : (
          <button
            key={entry.key}
            type="button"
            role="menuitem"
            tabIndex={-1}
            className="cs-menu-item"
            disabled={entry.disabled}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => handleSelect(entry)}
          >
            {compact ? null : (
              <span className="cs-menu-icon">{entry.icon}</span>
            )}
            <span className="cs-menu-label">{entry.label}</span>
            {!compact && entry.shortcut ? (
              <span className="cs-menu-shortcut">{entry.shortcut}</span>
            ) : null}
          </button>
        ),
      )}
    </div>
  );
}
