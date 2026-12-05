import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { MouseEvent as ReactMouseEvent, PointerEvent as ReactPointerEvent } from "react";
import { api, events } from "../api";
import { applyPlatform, applyTheme } from "../theme";
import type { ViewerPayload } from "../types";
import "./viewer.css";

const MIN_ZOOM = 0.05;
const MAX_ZOOM = 8;
const ZOOM_STEP = 1.16;
const CLICK_CLOSE_DELAY_MS = 260;

interface Size {
  width: number;
  height: number;
}

interface ViewState {
  zoom: number;
  x: number;
  y: number;
}

interface DragState {
  pointerId: number;
  startX: number;
  startY: number;
  originX: number;
  originY: number;
  inside: boolean;
}

function clampNumber(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function pixelFactor(dpr: number): number {
  return 1 / (dpr > 0 ? dpr : 1);
}

/** ui-spec §10.2: fit = min(1, min(viewW / imgW, viewH / imgH)). */
function fitScale(image: Size, viewport: Size, dpr: number): number {
  const factor = pixelFactor(dpr);
  if (!image.width || !image.height || !viewport.width || !viewport.height) return 1;
  return clampNumber(
    Math.min(
      1,
      Math.min(viewport.width / (image.width * factor), viewport.height / (image.height * factor)),
    ),
    MIN_ZOOM,
    1,
  );
}

/** ui-spec §10.3 offset constraints, per axis. */
function clampAxis(offset: number, displayLength: number, viewportLength: number): number {
  const diff = Math.abs(displayLength - viewportLength) / 2;
  const limit = diff < 1 ? Math.min(displayLength, viewportLength) / 2 : diff;
  return clampNumber(offset, -limit, limit);
}

function constrain(view: ViewState, image: Size, viewport: Size, dpr: number): ViewState {
  const factor = pixelFactor(dpr);
  return {
    zoom: view.zoom,
    x: clampAxis(view.x, image.width * factor * view.zoom, viewport.width),
    y: clampAxis(view.y, image.height * factor * view.zoom, viewport.height),
  };
}

/**
 * Frameless image viewer (ui-spec §10). The Rust side owns window sizing and
 * positioning; this component fills the window, fits the image, and handles
 * Cmd/Ctrl + wheel zoom, drag panning and the four close gestures.
 */
export default function Viewer() {
  const [payload, setPayload] = useState<ViewerPayload | null>(null);
  const [status, setStatus] = useState("正在加载…");
  const [natural, setNatural] = useState<Size | null>(null);
  const [failed, setFailed] = useState(false);
  const [viewport, setViewport] = useState<Size>({ width: 0, height: 0 });
  const [view, setView] = useState<ViewState>({ zoom: 1, x: 0, y: 0 });

  const surfaceRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<ViewState>(view);
  const viewportRef = useRef<Size>(viewport);
  const imageRef = useRef<Size | null>(null);
  const fitRef = useRef(true);
  const dragRef = useRef<DragState | null>(null);
  const dragMovedRef = useRef(false);
  const suppressClickRef = useRef(false);
  const closeTimerRef = useRef<number | null>(null);
  const closingRef = useRef(false);

  const dpr = window.devicePixelRatio || 1;

  const commitView = useCallback((next: ViewState) => {
    viewRef.current = next;
    setView(next);
  }, []);

  const imageSize = useMemo<Size | null>(() => {
    if (!payload) return null;
    if (payload.width > 0 && payload.height > 0) {
      return { width: payload.width, height: payload.height };
    }
    return natural;
  }, [payload, natural]);

  useEffect(() => {
    imageRef.current = imageSize;
  }, [imageSize]);

  useEffect(() => {
    viewportRef.current = viewport;
  }, [viewport]);

  const clearCloseTimer = useCallback(() => {
    if (closeTimerRef.current !== null) {
      window.clearTimeout(closeTimerRef.current);
      closeTimerRef.current = null;
    }
  }, []);

  const close = useCallback(() => {
    clearCloseTimer();
    if (closingRef.current) return;
    closingRef.current = true;
    void api.closeImageViewer().catch(() => {
      closingRef.current = false;
    });
  }, [clearCloseTimer]);

  const resetFit = useCallback(() => {
    const image = imageRef.current;
    if (!image) return;
    fitRef.current = true;
    commitView({
      zoom: fitScale(image, viewportRef.current, window.devicePixelRatio || 1),
      x: 0,
      y: 0,
    });
  }, [commitView]);

  /* -------------------------------------------------------------- bootstrap */

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const [data, snap] = await Promise.all([
          api.viewerPayload(),
          api.settingsSnapshot().catch(() => null),
        ]);
        if (cancelled) return;
        if (snap) {
          applyPlatform(snap.platform);
          applyTheme(snap.settings.theme);
        }
        if (data) {
          fitRef.current = true;
          setPayload(data);
        } else {
          setStatus("无法预览图片");
        }
      } catch {
        if (!cancelled) setStatus("无法预览图片");
      }
    })();

    const viewerListener = events
      .viewerItem((next) => {
        if (cancelled) return;
        clearCloseTimer();
        closingRef.current = false;
        fitRef.current = true;
        dragRef.current = null;
        dragMovedRef.current = false;
        suppressClickRef.current = false;
        setNatural(null);
        setFailed(false);
        setStatus("正在加载…");
        setPayload(next);
      })
      .catch(() => undefined);
    const settingsListener = events
      .settingsChanged((next) => applyTheme(next.theme))
      .catch(() => undefined);

    return () => {
      cancelled = true;
      void viewerListener.then((unlisten) => unlisten?.());
      void settingsListener.then((unlisten) => unlisten?.());
    };
  }, [clearCloseTimer]);

  /* ---------------------------------------------------------------- viewport */

  useEffect(() => {
    const surface = surfaceRef.current;
    if (!surface) return;
    const update = () => {
      setViewport({ width: surface.clientWidth, height: surface.clientHeight });
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(surface);
    return () => observer.disconnect();
  }, []);

  useLayoutEffect(() => {
    const image = imageSize;
    if (!image || !viewport.width || !viewport.height) return;
    if (fitRef.current) {
      commitView({ zoom: fitScale(image, viewport, window.devicePixelRatio || 1), x: 0, y: 0 });
    } else {
      commitView(constrain(viewRef.current, image, viewport, window.devicePixelRatio || 1));
    }
  }, [imageSize, viewport, commitView]);

  /* ------------------------------------------------------------------- wheel */

  useEffect(() => {
    const surface = surfaceRef.current;
    if (!surface) return;
    const onWheel = (event: WheelEvent) => {
      // Plain wheel is swallowed (ui-spec §10.2): no scroll, no zoom.
      event.preventDefault();
      clearCloseTimer();
      if (!event.metaKey && !event.ctrlKey) return;
      const image = imageRef.current;
      if (!image) return;
      const rect = surface.getBoundingClientRect();
      if (!rect.width || !rect.height) return;

      const delta = event.deltaMode === 1 ? event.deltaY * 16 : event.deltaY;
      const steps = -delta / 120;
      if (!steps) return;

      const current = viewRef.current;
      const nextZoom = clampNumber(
        current.zoom * Math.pow(ZOOM_STEP, steps),
        MIN_ZOOM,
        MAX_ZOOM,
      );
      if (nextZoom === current.zoom) return;

      const pointerX = event.clientX - rect.left - rect.width / 2;
      const pointerY = event.clientY - rect.top - rect.height / 2;
      const anchorX = (pointerX - current.x) / current.zoom;
      const anchorY = (pointerY - current.y) / current.zoom;

      fitRef.current = false;
      commitView(
        constrain(
          {
            zoom: nextZoom,
            x: pointerX - anchorX * nextZoom,
            y: pointerY - anchorY * nextZoom,
          },
          image,
          viewportRef.current,
          window.devicePixelRatio || 1,
        ),
      );
    };
    surface.addEventListener("wheel", onWheel, { passive: false });
    return () => surface.removeEventListener("wheel", onWheel);
  }, [clearCloseTimer, commitView]);

  /* ----------------------------------------------------------- close paths */

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      close();
    };
    const onBlur = () => close();
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("blur", onBlur);
      clearCloseTimer();
    };
  }, [close, clearCloseTimer]);

  /* --------------------------------------------------------------- pointing */

  const onPointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    const surface = surfaceRef.current;
    if (!surface) return;
    const rect = surface.getBoundingClientRect();
    const current = viewRef.current;
    const image = imageRef.current;
    const factor = pixelFactor(window.devicePixelRatio || 1);

    const localX = event.clientX - rect.left - rect.width / 2 - current.x;
    const localY = event.clientY - rect.top - rect.height / 2 - current.y;
    const inside =
      !!image &&
      Math.abs(localX) <= (image.width * factor * current.zoom) / 2 &&
      Math.abs(localY) <= (image.height * factor * current.zoom) / 2;

    dragMovedRef.current = false;
    suppressClickRef.current = false;
    dragRef.current = {
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      originX: current.x,
      originY: current.y,
      inside,
    };
    if (inside) {
      try {
        surface.setPointerCapture(event.pointerId);
      } catch {
        // Synthetic or already-released pointers cannot be captured.
      }
    }
  };

  const onPointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag || drag.pointerId !== event.pointerId || !drag.inside) return;
    const dx = event.clientX - drag.startX;
    const dy = event.clientY - drag.startY;
    if (!dragMovedRef.current && Math.hypot(dx, dy) > 0.1) dragMovedRef.current = true;
    if (!dragMovedRef.current) return;
    const image = imageRef.current;
    if (!image) return;
    commitView(
      constrain(
        { zoom: viewRef.current.zoom, x: drag.originX + dx, y: drag.originY + dy },
        image,
        viewportRef.current,
        window.devicePixelRatio || 1,
      ),
    );
  };

  const onPointerUp = (event: ReactPointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag || drag.pointerId !== event.pointerId) return;
    dragRef.current = null;
    const surface = surfaceRef.current;
    try {
      if (surface?.hasPointerCapture(event.pointerId)) {
        surface.releasePointerCapture(event.pointerId);
      }
    } catch {
      // Pointer already released (window blur / Esc).
    }
    suppressClickRef.current = dragMovedRef.current;
    dragMovedRef.current = false;
  };

  const onClick = (event: ReactMouseEvent<HTMLDivElement>) => {
    if (suppressClickRef.current) {
      suppressClickRef.current = false;
      return;
    }
    if (event.detail >= 2) {
      clearCloseTimer();
      resetFit();
      return;
    }
    clearCloseTimer();
    closeTimerRef.current = window.setTimeout(() => {
      closeTimerRef.current = null;
      close();
    }, CLICK_CLOSE_DELAY_MS);
  };

  /* ----------------------------------------------------------------- render */

  // Full-resolution PNG arrives as binary IPC and is turned into a blob URL;
  // a downscaled preview is used when the original cannot be read.
  const [source, setSource] = useState<string | null>(null);
  useEffect(() => {
    const itemId = payload?.item_id;
    if (!itemId) {
      setSource(null);
      return;
    }
    let objectUrl: string | null = null;
    let cancelled = false;
    setSource(null);
    void api
      .imageFull(itemId)
      .then((buffer) => {
        if (cancelled) return;
        const blob = new Blob([buffer], { type: "image/png" });
        objectUrl = URL.createObjectURL(blob);
        setSource(objectUrl);
      })
      .catch(async () => {
        const fallback = await api.imagePreview(itemId, 2400).catch(() => null);
        if (!cancelled) setSource(fallback);
      });
    return () => {
      cancelled = true;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [payload?.item_id]);
  const baseWidth = imageSize ? imageSize.width * pixelFactor(dpr) : 0;
  const baseHeight = imageSize ? imageSize.height * pixelFactor(dpr) : 0;
  const showHint = !!imageSize && !failed;

  return (
    <div className="viewer-root">
      <div className="frosted-shell viewer-shell">
        <div
          ref={surfaceRef}
          className="viewer-surface"
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={onPointerUp}
          onClick={onClick}
        >
          {source && !failed ? (
            <img
              key={`${payload?.item_id ?? ""}:${source}`}
              className="viewer-image"
              src={source}
              alt={payload?.title ?? ""}
              draggable={false}
              onDragStart={(event) => event.preventDefault()}
              style={
                imageSize
                  ? {
                      width: baseWidth,
                      height: baseHeight,
                      marginLeft: -baseWidth / 2,
                      marginTop: -baseHeight / 2,
                      transform: `translate(${view.x}px, ${view.y}px) scale(${view.zoom})`,
                    }
                  : { visibility: "hidden" }
              }
              onLoad={(event) => {
                const image = event.currentTarget;
                if (image.naturalWidth > 0 && image.naturalHeight > 0) {
                  setNatural({ width: image.naturalWidth, height: image.naturalHeight });
                }
                setStatus("");
              }}
              onError={() => {
                setFailed(true);
                setStatus("无法预览图片");
              }}
            />
          ) : null}

          {!source || failed || !imageSize ? (
            <div className="viewer-status">{status || "无法预览图片"}</div>
          ) : null}

          {showHint ? (
            <div className="viewer-hint">
              {imageSize.width} × {imageSize.height} · {Math.round(view.zoom * 100)}%
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
}
