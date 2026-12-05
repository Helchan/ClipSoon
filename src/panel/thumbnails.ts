/** Lazy image thumbnails for list rows (ui-spec §4.2, §16 cache behaviour). */

import { useEffect, useState } from "react";
import { api } from "../api";
import type { ClipItem } from "../types";

/** id+size → asset URL, or null for a failed/absent thumbnail. */
const urlCache = new Map<string, string | null>();
const inFlight = new Map<string, Promise<string | null>>();

let cachedPlatform = "";
let cachedTarget = 0;

/** Request 2× the CSS thumbnail size (physical pixels), as the spec asks. */
function thumbTargetPx(): number {
  const platform = document.documentElement.dataset.platform ?? "";
  if (platform !== cachedPlatform || cachedTarget === 0) {
    const raw = getComputedStyle(document.documentElement).getPropertyValue(
      "--thumb-size",
    );
    const parsed = Number.parseFloat(raw);
    const logical = Number.isFinite(parsed) && parsed > 0 ? parsed : 30;
    cachedTarget = Math.round(logical * 2);
    cachedPlatform = platform;
  }
  return cachedTarget;
}

function loadThumbnail(id: string, target: number): Promise<string | null> {
  const key = `${id}:${target}`;
  const cached = urlCache.get(key);
  if (cached !== undefined) {
    return Promise.resolve(cached);
  }
  const existing = inFlight.get(key);
  if (existing) {
    return existing;
  }
  const request = api
    .imageThumbnail(id, target)
    .then((url) => {
      urlCache.set(key, url);
      return url;
    })
    .catch(() => {
      urlCache.set(key, null);
      return null;
    })
    .finally(() => {
      inFlight.delete(key);
    });
  inFlight.set(key, request);
  return request;
}

/**
 * Resolves the thumbnail for an image clip. Non-image items (and items without
 * an image path) resolve to null so the row renders the T/F placeholder.
 */
export function useThumbnail(item: ClipItem | null): string | null {
  const id = item && item.kind === "image" && item.image_path ? item.id : null;
  const target = thumbTargetPx();
  const key = id ? `${id}:${target}` : null;
  const [url, setUrl] = useState<string | null>(() => {
    if (!key) {
      return null;
    }
    return urlCache.get(key) ?? null;
  });

  useEffect(() => {
    if (!id || !key) {
      setUrl(null);
      return;
    }
    const cached = urlCache.get(key);
    if (cached !== undefined) {
      setUrl(cached);
      return;
    }
    let active = true;
    void loadThumbnail(id, target).then((next) => {
      if (active) {
        setUrl(next);
      }
    });
    return () => {
      active = false;
    };
  }, [id, key, target]);

  return url;
}

/**
 * Preview-pane image for one clip: `undefined` while loading, `null` when the
 * image is missing/unreadable, otherwise a `data:` URL of the scaled PNG.
 */
export function useImagePreview(id: string | null, maxEdge: number): string | null | undefined {
  const [source, setSource] = useState<string | null | undefined>(undefined);

  useEffect(() => {
    if (!id) {
      setSource(null);
      return;
    }
    let cancelled = false;
    setSource(undefined);
    void api
      .imagePreview(id, maxEdge)
      .then((url) => {
        if (!cancelled) {
          setSource(url);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setSource(null);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [id, maxEdge]);

  return source;
}
