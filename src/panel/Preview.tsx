/** Right-hand preview stack and information grid (ui-spec §5). */

import { Fragment, useEffect, useRef, useState } from "react";
import { useImagePreview } from "./thumbnails";
import { api } from "../api";
import type { ClipItem, ClipKind } from "../types";
import { ContextMenu, type MenuEntry } from "./ContextMenu";
import { FileGlyphIcon, ImageGlyphIcon } from "./icons";
import {
  characterCount,
  fileName,
  fileDirectory,
  formatBytes,
  formatTimestamp,
  isImagePath,
  kindLabel,
} from "./format";

interface PreviewProps {
  selection: ClipItem[];
  onOpenViewer: (id: string) => void;
  onClearSearchSelection: () => void;
}

export function Preview({
  selection,
  onOpenViewer,
  onClearSearchSelection,
}: PreviewProps) {
  const single = selection.length === 1 ? selection[0] : null;

  return (
    <div className="detail-pane" onContextMenu={(event) => event.preventDefault()}>
      <div className="preview-stack">
        {selection.length > 1 ? (
          <MultiPreview items={selection} />
        ) : single ? (
          single.kind === "image" ? (
            <ImagePreview item={single} onOpenViewer={onOpenViewer} />
          ) : single.kind === "files" ? (
            isTextFileSelection(single) ? (
              <TextFilePreview path={single.files[0]} />
            ) : (
              <FilesPreview item={single} />
            )
          ) : (
            <TextPreview
              text={single.text}
              onClearSearchSelection={onClearSearchSelection}
            />
          )
        ) : (
          <div className="preview-empty" />
        )}
      </div>
      {selection.length > 0 ? (
        <>
          <div className="info-divider" />
          <Information selection={selection} />
        </>
      ) : null}
    </div>
  );
}

interface TextPreviewProps {
  text: string;
  onClearSearchSelection: () => void;
}

/** Clipboard API with a selection-based fallback for older webviews. */
async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    return;
  } catch {
    // Fall through to execCommand using the live preview selection.
  }
  try {
    document.execCommand("copy");
  } catch (error) {
    console.error("复制失败", error);
  }
}

function TextPreview({ text, onClearSearchSelection }: TextPreviewProps) {
  const textRef = useRef<HTMLDivElement>(null);
  const [menu, setMenu] = useState<{
    x: number;
    y: number;
    hasSelection: boolean;
  } | null>(null);

  const copySelection = () => {
    const selected = window.getSelection()?.toString() ?? "";
    if (!selected) {
      return;
    }
    void copyText(selected);
  };

  const selectAllText = () => {
    const node = textRef.current;
    if (!node) {
      return;
    }
    const range = document.createRange();
    range.selectNodeContents(node);
    const selection = window.getSelection();
    if (!selection) {
      return;
    }
    selection.removeAllRanges();
    selection.addRange(range);
  };

  const entries: MenuEntry[] = [
    { kind: "item", key: "copy", label: "复制", disabled: !menu?.hasSelection },
    { kind: "item", key: "select-all", label: "全选", disabled: text.length === 0 },
  ];

  return (
    <>
      <div
        ref={textRef}
        className="text-preview styled-scroll"
        onMouseUp={() => {
          if (window.getSelection()?.toString()) {
            onClearSearchSelection();
          }
        }}
        onContextMenu={(event) => {
          event.preventDefault();
          const selection = window.getSelection();
          setMenu({
            x: event.clientX,
            y: event.clientY,
            hasSelection: Boolean(
              selection && !selection.isCollapsed && selection.toString(),
            ),
          });
        }}
      >
        {text}
      </div>
      {menu ? (
        <ContextMenu
          compact
          x={menu.x}
          y={menu.y}
          entries={entries}
          onSelect={(key) => {
            if (key === "copy") {
              copySelection();
            } else if (key === "select-all") {
              selectAllText();
            }
            setMenu(null);
          }}
          onClose={() => setMenu(null)}
        />
      ) : null}
    </>
  );
}

function ImagePreview({
  item,
  onOpenViewer,
}: {
  item: ClipItem;
  onOpenViewer: (id: string) => void;
}) {
  const path = item.image_path;
  // The preview is decoded and downscaled by the backend, so no file-protocol
  // scope is needed and huge screenshots never reach the webview at full size.
  const src = useImagePreview(item.kind === "image" && path ? item.id : null, 1400);
  const state: "loading" | "ready" | "error" = !path
    ? "error"
    : src === undefined
      ? "loading"
      : src
        ? "ready"
        : "error";
  const placeholder = !path
    ? "图片预览"
    : state === "error"
      ? "无法预览图片"
      : state === "loading"
        ? "正在加载预览…"
        : "";

  return (
    <div
      className={`image-preview${state === "ready" ? " is-ready" : ""}`}
      title={state === "ready" ? "点击打开图片预览" : undefined}
      onClick={() => {
        if (state === "ready" && item.kind === "image") {
          onOpenViewer(item.id);
        }
      }}
    >
      {src ? (
        <img
          src={src}
          alt={item.title}
          draggable={false}
          style={{ visibility: state === "ready" ? "visible" : "hidden" }}
        />
      ) : null}
      {placeholder ? (
        <span className="preview-placeholder">{placeholder}</span>
      ) : null}
    </div>
  );
}

/** Extensions that get the read-only "first 220 characters" preview (§5.4). */
const TEXT_FILE_EXTENSIONS = new Set([
  ".txt", ".text", ".md", ".markdown", ".json", ".jsonc", ".yaml", ".yml",
  ".toml", ".ini", ".cfg", ".conf", ".log", ".csv", ".tsv", ".xml", ".html",
  ".htm", ".css", ".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx", ".py", ".rs",
  ".go", ".java", ".kt", ".c", ".h", ".cc", ".cpp", ".hpp", ".sh", ".bash",
  ".zsh", ".fish", ".sql", ".graphql", ".env", ".gitignore", ".dockerfile",
]);

const TEXT_PREVIEW_LIMIT = 220;

function isTextFileSelection(item: ClipItem): boolean {
  if (item.kind !== "files" || item.files.length !== 1) {
    return false;
  }
  const name = fileName(item.files[0]).toLowerCase();
  const dot = name.lastIndexOf(".");
  if (dot <= 0) {
    return false;
  }
  return TEXT_FILE_EXTENSIONS.has(name.slice(dot));
}

/** Read-only preview of a single text file, truncated like the old panel. */
function TextFilePreview({ path }: { path: string }) {
  const [content, setContent] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    setContent(null);
    void api
      .previewTextFile(path, TEXT_PREVIEW_LIMIT)
      .then((text) => {
        if (!cancelled) {
          setContent(text);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setContent("");
        }
      });
    return () => {
      cancelled = true;
    };
  }, [path]);

  if (content === null) {
    return (
      <div className="text-preview">
        <span className="preview-placeholder">正在加载预览…</span>
      </div>
    );
  }
  if (!content) {
    return (
      <div className="text-preview">
        <span className="preview-placeholder">无法预览该文件</span>
      </div>
    );
  }
  const truncated = content.length >= TEXT_PREVIEW_LIMIT;
  return (
    <div
      className="text-preview styled-scroll"
      onContextMenu={(event) => event.preventDefault()}
    >
      <div className="text-preview-body is-file">
        {truncated ? `${content}...` : content}
      </div>
    </div>
  );
}

function FilesPreview({ item }: { item: ClipItem }) {
  if (item.files.length === 0) {
    return (
      <div className="files-preview">
        <span className="preview-placeholder">—</span>
      </div>
    );
  }
  return (
    <div className="files-preview styled-scroll">
      {item.files.map((path, index) => {
        const dir = fileDirectory(path);
        return (
          <div className="file-row" key={`${path}:${index}`}>
            {isImagePath(path) ? (
              <ImageGlyphIcon size={15} />
            ) : (
              <FileGlyphIcon size={15} />
            )}
            <div className="file-text">
              <div className="file-name">{fileName(path)}</div>
              {dir ? <div className="file-dir">{dir}</div> : null}
            </div>
          </div>
        );
      })}
    </div>
  );
}

const KIND_ORDER: ClipKind[] = ["text", "image", "files"];

function describeSelection(items: ClipItem[]): string {
  const counts = new Map<ClipKind, number>();
  items.forEach((item) => {
    counts.set(item.kind, (counts.get(item.kind) ?? 0) + 1);
  });
  return KIND_ORDER.filter((kind) => counts.has(kind))
    .map((kind) => `${kindLabel(kind)} ${counts.get(kind)}`)
    .join(" · ");
}

function MultiPreview({ items }: { items: ClipItem[] }) {
  return (
    <div className="multi-preview">
      <div className="multi-count">已选择 {items.length} 项</div>
      <div className="multi-detail">{describeSelection(items)}</div>
    </div>
  );
}

interface InfoRow {
  label: string;
  value: string;
}

function informationRows(selection: ClipItem[]): InfoRow[] {
  if (selection.length !== 1) {
    const kinds = new Set(selection.map((item) => item.kind));
    const latest = Math.max(...selection.map((item) => item.created_at));
    return [
      {
        label: "类型",
        value:
          kinds.size === 1
            ? kindLabel(selection[0].kind)
            : "混合",
      },
      { label: "时间", value: formatTimestamp(latest) },
    ];
  }

  const item = selection[0];
  const rows: InfoRow[] = [{ label: "类型", value: kindLabel(item.kind) }];
  if (item.kind === "text") {
    rows.push({ label: "字数", value: `${characterCount(item.text)} 字` });
  } else if (item.kind === "image") {
    rows.push({ label: "图片大小", value: formatBytes(item.byte_size) });
    rows.push({
      label: "尺寸",
      value:
        item.width > 0 && item.height > 0
          ? `${item.width} × ${item.height}`
          : "—",
    });
  } else {
    rows.push({
      label: "路径",
      value: item.files.length > 0 ? item.files.join("\n") : "—",
    });
  }
  rows.push({ label: "来源", value: item.source_app.trim() || "—" });
  rows.push({ label: "时间", value: formatTimestamp(item.created_at) });
  return rows;
}

function Information({ selection }: { selection: ClipItem[] }) {
  const rows = informationRows(selection);
  return (
    <div className="information styled-scroll">
      <div className="info-title">信息</div>
      <div className="info-grid">
        {rows.map((row) => (
          <Fragment key={row.label}>
            <div className="info-label">{row.label}</div>
            <div className="info-value">{row.value}</div>
          </Fragment>
        ))}
      </div>
    </div>
  );
}
