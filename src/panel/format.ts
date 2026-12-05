/** Small presentation helpers shared by the panel components (ui-spec §4–§5). */

import type { ClipItem, ClipKind } from "../types";

const IMAGE_EXTENSIONS = new Set([
  ".avif",
  ".bmp",
  ".gif",
  ".heic",
  ".heif",
  ".ico",
  ".jfif",
  ".jpeg",
  ".jpg",
  ".pbm",
  ".pgm",
  ".png",
  ".ppm",
  ".svg",
  ".svgz",
  ".tif",
  ".tiff",
  ".webp",
  ".xbm",
  ".xpm",
]);

/** File name for both POSIX and Windows paths (mirrors `model::file_name`). */
export function fileName(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

/** Directory part of a path, or an empty string for a bare file name. */
export function fileDirectory(path: string): string {
  const index = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return index > 0 ? path.slice(0, index) : "";
}

/** ui-spec §4.5 image extension set. */
export function isImagePath(path: string): boolean {
  const name = fileName(path);
  const dot = name.lastIndexOf(".");
  if (dot <= 0) {
    return false;
  }
  return IMAGE_EXTENSIONS.has(name.slice(dot).toLowerCase());
}

/** Image previews are only available for real image clips (backend + asset scope). */
export function imagePathFor(item: ClipItem): string | null {
  return item.kind === "image" && item.image_path ? item.image_path : null;
}

export function kindLabel(kind: ClipKind): string {
  switch (kind) {
    case "text":
      return "文本";
    case "image":
      return "图片";
    case "files":
      return "文件";
  }
}

/** Mirrors `model::format_bytes` (B without decimals, others with one decimal). */
export function formatBytes(bytes: number): string {
  let value = Math.max(0, bytes);
  for (const unit of ["B", "KB", "MB", "GB"]) {
    if (value < 1024 || unit === "GB") {
      return unit === "B" ? `${Math.round(value)} B` : `${value.toFixed(1)} ${unit}`;
    }
    value /= 1024;
  }
  return "0 B";
}

/** `created_at`/`updated_at` are epoch seconds (f64). */
export function formatTimestamp(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) {
    return "—";
  }
  const date = new Date(seconds * 1000);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(
    date.getHours(),
  )}:${pad(date.getMinutes())}`;
}

/** Titles are single line in the list: newlines become spaces before eliding (§4.3). */
export function compactTitle(title: string): string {
  return title.replace(/[\r\n]+/g, " ");
}

export function characterCount(text: string): number {
  return [...text].length;
}
