/**
 * Zoom and pan for 2D figure cards (mermaid, flow, svg).
 *
 * The arithmetic is kept free of the DOM so it can be unit-tested: a view is a
 * zoom level plus a translation in CSS pixels, and every helper returns a new
 * plain object.
 *
 * Why a CSS transform and not the SVG `viewBox`: the save-as-PNG path
 * (`figurePng.ts`) rasterises from the `viewBox`, so a zoom that lived there
 * would save the zoomed window instead of the whole drawing. The transform
 * wraps the SVG instead, so the saved file is still the whole picture.
 */

/** Smallest and largest scale a card accepts. */
export const MIN_ZOOM = 0.5;
export const MAX_ZOOM = 4;
/** One step of the `+` and `-` buttons. */
export const ZOOM_STEP = 1.25;
/** Sensitivity of one Ctrl+wheel notch: scale per pixel of `deltaY`. */
export const WHEEL_FACTOR = 0.0022;

/** A card's current view. `x`/`y` are the content's offset in CSS pixels. */
export interface ZoomView {
  zoom: number;
  x: number;
  y: number;
}

export interface Size {
  width: number;
  height: number;
}

/** The four sides of a box's padding, in CSS pixels. */
export interface Insets {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export interface Point {
  x: number;
  y: number;
}

export const HOME_VIEW: ZoomView = { zoom: 1, x: 0, y: 0 };

/** Keep a zoom level inside `[MIN_ZOOM, MAX_ZOOM]`. */
export function clampZoom(zoom: number): number {
  if (!Number.isFinite(zoom)) return 1;
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom));
}

/**
 * Scale `view` to `zoom`, keeping the content point under `anchor` fixed.
 * `anchor` is measured from the viewport's top-left corner, so a zoom at the
 * pointer keeps what is under the pointer under the pointer.
 */
export function zoomAround(view: ZoomView, zoom: number, anchor: Point): ZoomView {
  const to = clampZoom(zoom);
  const ratio = to / view.zoom;
  return {
    zoom: to,
    x: anchor.x - (anchor.x - view.x) * ratio,
    y: anchor.y - (anchor.y - view.y) * ratio,
  };
}

/**
 * Keep the content from leaving the viewport's content box (the viewport less
 * its `insets`): it may move until its far edge reaches the box's near edge,
 * never further. Content smaller than the box at this zoom is centred in it
 * instead, and the offsets are measured from the viewport's own origin, so a
 * card with padding puts its drawing back where the layout had it.
 */
export function clampPan(
  view: ZoomView,
  viewport: Size,
  content: Size,
  insets: Insets = { top: 0, right: 0, bottom: 0, left: 0 },
): ZoomView {
  const width = content.width * view.zoom;
  const height = content.height * view.zoom;
  const room = {
    width: viewport.width - insets.left - insets.right,
    height: viewport.height - insets.top - insets.bottom,
  };
  return {
    ...view,
    x: width <= room.width
      ? insets.left + (room.width - width) / 2
      : Math.min(insets.left, Math.max(insets.left + room.width - width, view.x)),
    y: height <= room.height
      ? insets.top + (room.height - height) / 2
      : Math.min(insets.top, Math.max(insets.top + room.height - height, view.y)),
  };
}

/** Round a scale so `1.2499999` prints as `125%`, not `124.99999%`. */
export function zoomPercent(zoom: number): number {
  return Math.round(zoom * 100);
}

// ─── Remembered level ──────────────────────────────────────────────────────

/**
 * The zoom level each diagram was last left at, by the hash of its source.
 *
 * A figure card is cached (newest 48) and a diagram the user zoomed into,
 * scrolled away from and back to is rebuilt once it fell out of that cache;
 * without this it would come back at 100%. Only the level is kept, never the
 * pan offsets: they are pixels in a viewport the old card measured, and the
 * rebuilt card may have another width. `ZoomOptions.initial` restores one.
 */
export class ZoomMemory {
  private readonly levels = new Map<string, number>();

  constructor(private readonly limit: number) {}

  /** The level `key` was last left at; 1 when it was never zoomed. */
  read(key: string): number {
    return this.levels.get(key) ?? 1;
  }

  /** Record the level, as most recent. A card back at 100% drops its entry. */
  write(key: string, zoom: number): void {
    this.levels.delete(key);
    if (zoom !== 1) this.levels.set(key, zoom);
    while (this.levels.size > this.limit) {
      const oldest = this.levels.keys().next().value;
      if (oldest === undefined) break;
      this.levels.delete(oldest);
    }
  }
}

// ─── Element side ───────────────────────────────────────────────────────────

/** What a zoomable card exposes to the controller. */
export interface ZoomHost {
  /** The clipping box: its size is the zoom viewport, and it clips overflow. */
  viewport: HTMLElement;
  /** The element that moves and scales; it is the SVG's direct parent. */
  stage: HTMLElement;
  /** The drawing; its layout size (untransformed) is the content size. */
  svg: SVGSVGElement;
  /**
   * Put a re-rendered SVG back inside the stage. A card that replaces its
   * viewport's content (mermaid does, on a theme switch) drops the stage with
   * the old SVG, so the new node has to be wrapped again before the view can
   * be written to it.
   */
  wrap?: (svg: SVGSVGElement) => void;
}

/** A controller keeps the view and lets the caption buttons read and set it. */
export interface ZoomControl {
  /** Current zoom level. */
  zoom: () => number;
  /** The whole view, for a card that keeps it across a rebuild. */
  view: () => ZoomView;
  /** Is the card away from its home view? */
  moved: () => boolean;
  /** Step the zoom by `factor` about the viewport centre. */
  step: (factor: number) => void;
  /** Back to 100%, pan cleared. */
  home: () => void;
  /**
   * Re-apply the view after the card replaced its SVG (a theme switch
   * re-renders). The new node is bound in place of the old one.
   */
  rebind: (svg: SVGSVGElement) => void;
  /** Remove the listeners and the inline styles. */
  dispose: () => void;
}

/**
 * Write a view to the stage: a CSS transform with its origin at the top-left
 * corner, so `x`/`y` are the offset of the content's own top-left corner.
 */
function writeView(stage: HTMLElement, view: ZoomView): void {
  const atHome = view.zoom === 1 && view.x === 0 && view.y === 0;
  if (atHome) {
    stage.style.removeProperty("transform");
    stage.style.removeProperty("transform-origin");
    delete stage.dataset.diagramZoom;
    delete stage.dataset.diagramPannable;
    return;
  }
  stage.style.transformOrigin = "0 0";
  stage.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.zoom})`;
  stage.dataset.diagramZoom = String(view.zoom);
  // Below 100% the whole drawing is on screen: nothing to drag, so no grab
  // cursor and no pan listener — the attribute is the CSS hook for both.
  if (view.zoom > 1) stage.dataset.diagramPannable = "1";
  else delete stage.dataset.diagramPannable;
}

/**
 * Wire one card: Ctrl+wheel zooms at the pointer, a drag pans once the content
 * is larger than the viewport, and the view is clamped so the drawing never
 * leaves the card. A plain wheel event is left alone, so the transcript still
 * scrolls under the pointer.
 */
export interface ZoomOptions {
  /** Called after every view change, so a card can keep anything derived from the level in step. */
  onChange?: () => void;
  /**
   * The view a rebuilt card starts from. Only the zoom level is honoured: the
   * offsets are pixels in a viewport the old card measured, and a card that
   * comes back at another width has no use for them. The drawing is zoomed
   * about the viewport centre instead.
   */
  initial?: Pick<ZoomView, "zoom">;
}

export function attachDiagramZoom(host: ZoomHost, options: ZoomOptions = {}): ZoomControl {
  const viewport = host.viewport;
  const stage = host.stage;
  let svg = host.svg;
  let view: ZoomView = { ...HOME_VIEW, ...(options.initial ? { zoom: clampZoom(options.initial.zoom) } : {}) };
  const onChange = options.onChange;

  const viewportSize = (): Size => ({
    width: viewport.clientWidth,
    height: viewport.clientHeight,
  });

  /** The viewport's padding, which is not room the drawing may occupy. */
  const insets = (): Insets => {
    const style = window.getComputedStyle(viewport);
    const read = (side: string): number => Number.parseFloat(style.getPropertyValue(side)) || 0;
    return { top: read("padding-top"), right: read("padding-right"), bottom: read("padding-bottom"), left: read("padding-left") };
  };

  /** The content's size at zoom 1. The bounding box carries the current scale. */
  const contentSize = (): Size => {
    const box = svg.getBoundingClientRect();
    const width = view.zoom === 0 ? box.width : box.width / view.zoom;
    const height = view.zoom === 0 ? box.height : box.height / view.zoom;
    return { width, height };
  };

  const set = (next: ZoomView, keep = false): void => {
    // At 100% the layout already centres the drawing in the viewport (the
    // viewport is a centred flex box), so the home view is the plain origin.
    // A transform there would only add a grab cursor and hide the scrollbar
    // a wide card is meant to have.
    // `keep` is for a re-render: the same drawing came back in a new node,
    // and measuring it before its layout settles would move the view.
    view =
      keep || (next.zoom === 1 && next.x === 0 && next.y === 0)
        ? { ...next }
        : clampPan(next, viewportSize(), contentSize(), insets());
    writeView(stage, view);
    onChange?.();
  };

  const localPoint = (event: MouseEvent): Point => {
    const rect = viewport.getBoundingClientRect();
    return { x: event.clientX - rect.left, y: event.clientY - rect.top };
  };

  const onWheel = (event: WheelEvent): void => {
    if (!event.ctrlKey) return;
    event.preventDefault();
    const next = view.zoom * Math.exp(-event.deltaY * WHEEL_FACTOR);
    set(zoomAround(view, next, localPoint(event)));
  };
  viewport.addEventListener("wheel", onWheel, { passive: false });

  // Pan by dragging, only once the content overflows the viewport. A drag that
  // started as a click must still let links and text selection work, so the
  // pointer is captured only after it has moved a few pixels.
  let drag: { id: number; x: number; y: number; viewX: number; viewY: number } | null = null;

  const onPointerDown = (event: PointerEvent): void => {
    if (event.button !== 0) return;
    // Nothing to pan while the whole drawing is on screen.
    if (view.zoom <= 1) return;
    drag = {
      id: event.pointerId,
      x: event.clientX,
      y: event.clientY,
      viewX: view.x,
      viewY: view.y,
    };
  };

  const onPointerMove = (event: PointerEvent): void => {
    if (!drag || drag.id !== event.pointerId) return;
    const dx = event.clientX - drag.x;
    const dy = event.clientY - drag.y;
    if (!viewport.hasPointerCapture(event.pointerId) && Math.hypot(dx, dy) < 4) return;
    if (!viewport.hasPointerCapture(event.pointerId)) {
      try {
        viewport.setPointerCapture(event.pointerId);
      } catch {
        /* a synthetic or already-released pointer: the drag still tracks moves */
      }
      viewport.dataset.panning = "1";
    }
    set({ zoom: view.zoom, x: drag.viewX + dx, y: drag.viewY + dy });
  };

  const onPointerUp = (event: PointerEvent): void => {
    if (!drag || drag.id !== event.pointerId) return;
    drag = null;
    delete viewport.dataset.panning;
    if (viewport.hasPointerCapture(event.pointerId)) {
      viewport.releasePointerCapture(event.pointerId);
    }
  };

  viewport.addEventListener("pointerdown", onPointerDown);
  viewport.addEventListener("pointermove", onPointerMove);
  viewport.addEventListener("pointerup", onPointerUp);
  viewport.addEventListener("pointercancel", onPointerUp);

  // A rebuilt card starts where the old one was left. Its offsets are
  // dropped (see `ZoomOptions.initial`), so the drawing is centred in the
  // new viewport by the clamp — and the stage carries the transform from
  // its first frame, instead of flashing at 100% first. This is a restore,
  // not a change the user made, so `onChange` is not told: the card's own
  // bookkeeping (`addZoomControls`) also still holds no reference to this
  // controller while it is being constructed.
  if (view.zoom !== 1) {
    view = clampPan(view, viewportSize(), contentSize(), insets());
    writeView(stage, view);
  }

  return control();

  /** Built last so every closure above already exists. */
  function control(): ZoomControl {
    return {
      zoom: () => view.zoom,
      view: () => view,
      moved: () => view.zoom !== 1 || view.x !== 0 || view.y !== 0,
      step: (factor) => {
        const box = viewportSize();
        set(zoomAround(view, view.zoom * factor, { x: box.width / 2, y: box.height / 2 }));
      },
      home: () => set({ ...HOME_VIEW }),
      rebind: (next) => {
        host.wrap?.(next);
        svg = next;
        set(view, true);
      },
      dispose: () => {
        viewport.removeEventListener("wheel", onWheel);
        viewport.removeEventListener("pointerdown", onPointerDown);
        viewport.removeEventListener("pointermove", onPointerMove);
        viewport.removeEventListener("pointerup", onPointerUp);
        viewport.removeEventListener("pointercancel", onPointerUp);
        delete viewport.dataset.panning;
        writeView(stage, HOME_VIEW);
      },
    };
  }
}
