/** Scrolling history list and row rendering (ui-spec §4). */

import { useEffect, useRef, useState } from "react";
import type { ClipItem } from "../types";
import { compactTitle } from "./format";
import { StarIcon } from "./icons";
import { useThumbnail } from "./thumbnails";

interface ClipListProps {
  items: ClipItem[];
  selectedIds: Set<string>;
  currentId: string | null;
  resetToken: number;
  onSelect: (
    item: ClipItem,
    modifiers: { toggle: boolean; range: boolean },
  ) => void;
  onActivate: (item: ClipItem) => void;
  onContextMenu: (item: ClipItem, x: number, y: number) => void;
}

export function ClipList({
  items,
  selectedIds,
  currentId,
  resetToken,
  onSelect,
  onActivate,
  onContextMenu,
}: ClipListProps) {
  const listRef = useRef<HTMLDivElement>(null);
  const rowRefs = useRef(new Map<string, HTMLDivElement>());

  useEffect(() => {
    const list = listRef.current;
    if (list) {
      list.scrollTop = 0;
    }
  }, [resetToken]);

  useEffect(() => {
    if (!currentId) {
      return;
    }
    const row = rowRefs.current.get(currentId);
    row?.scrollIntoView({ block: "nearest" });
  }, [currentId, items]);

  return (
    <div
      ref={listRef}
      className="clip-list styled-scroll"
      role="listbox"
      aria-label="剪贴板历史"
      tabIndex={-1}
    >
      {items.map((item) => (
        <ClipRow
          key={item.id}
          item={item}
          selected={selectedIds.has(item.id)}
          registerRow={(node) => {
            if (node) {
              rowRefs.current.set(item.id, node);
            } else {
              rowRefs.current.delete(item.id);
            }
          }}
          onSelect={onSelect}
          onActivate={onActivate}
          onContextMenu={onContextMenu}
        />
      ))}
    </div>
  );
}

interface ClipRowProps {
  item: ClipItem;
  selected: boolean;
  registerRow: (node: HTMLDivElement | null) => void;
  onSelect: (
    item: ClipItem,
    modifiers: { toggle: boolean; range: boolean },
  ) => void;
  onActivate: (item: ClipItem) => void;
  onContextMenu: (item: ClipItem, x: number, y: number) => void;
}

function ClipRow({
  item,
  selected,
  registerRow,
  onSelect,
  onActivate,
  onContextMenu,
}: ClipRowProps) {
  const thumbnail = useThumbnail(item.kind === "image" ? item : null);
  const [broken, setBroken] = useState(false);

  useEffect(() => {
    setBroken(false);
  }, [thumbnail]);

  const showImage = Boolean(thumbnail) && !broken;
  // Placeholder glyphs: T for text, F for files, a picture frame for images
  // whose thumbnail is still loading or unavailable (ui-spec §4.2).
  const letter = item.kind === "text" ? "T" : item.kind === "files" ? "F" : "";

  return (
    <div
      ref={registerRow}
      className={`clip-row${selected ? " is-selected" : ""}`}
      role="option"
      aria-selected={selected}
      onMouseDown={(event) => {
        if (event.button === 0) {
          event.preventDefault();
        }
      }}
      onClick={(event) =>
        onSelect(item, {
          toggle: event.metaKey || event.ctrlKey,
          range: event.shiftKey,
        })
      }
      onDoubleClick={() => onActivate(item)}
      onContextMenu={(event) => {
        event.preventDefault();
        onContextMenu(item, event.clientX, event.clientY);
      }}
    >
      <div className="clip-row-inner">
        <div className="clip-thumb">
          {showImage && thumbnail ? (
            <img
              className="clip-thumb-image"
              src={thumbnail}
              alt=""
              draggable={false}
              loading="lazy"
              onError={() => setBroken(true)}
            />
          ) : item.kind === "image" ? (
            <span className="clip-thumb-letter clip-thumb-glyph" aria-hidden="true">
              <PictureGlyph />
            </span>
          ) : (
            <span className="clip-thumb-letter">{letter}</span>
          )}
        </div>
        <span className="clip-row-title">{compactTitle(item.title)}</span>
        {item.is_favorite ? (
          <span className="clip-star" aria-label="已收藏">
            <StarIcon size={16} />
          </span>
        ) : null}
      </div>
    </div>
  );
}

/** Minimal picture-frame glyph used while an image thumbnail is unavailable. */
function PictureGlyph() {
  return (
    <svg width="15" height="15" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <rect x="1.6" y="2.6" width="12.8" height="10.8" rx="2" stroke="currentColor" strokeWidth="1.2" />
      <circle cx="5.6" cy="6.2" r="1.15" fill="currentColor" />
      <path d="M2.4 11.6l3.3-3.1 2.3 2.1 2.2-2.4 3.4 3.4" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}
