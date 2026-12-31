/**
 * Mounts the figures of one reply into the transcript.
 *
 * `ChatMessage` writes the rendered markdown with `innerHTML`, so a figure
 * cannot be a React node; what it leaves behind is an invisible slot token
 * (see `figures.ts`). This module swaps each token for a real `<figure>` card —
 * a sanitised `<svg>` for 2D, a three.js canvas for 3D, a caption with the save
 * action — and caches it, because the whole subtree is replaced on every
 * streamed token. Rebuilding a three.js scene (or losing the orbit angle a user
 * just dragged) on each token would make the card flicker and fight the
 * pointer, so the cached element is *moved* back into the new tree instead:
 * the canvas keeps its pixels and the listeners stay attached.
 */

import { writeText as tauriWriteText } from "@tauri-apps/plugin-clipboard-manager";

import { openFiguresDir, openWebTarget, openWorkspaceTarget, saveFigure, saveFigureHtml } from "../api";
import { t as text } from "../i18n";
import {
  defaultView,
  disposeCarve,
  parseCarve,
  renderCarve,
  type CarvePalette,
  type CarveScene,
  type CarveView,
} from "./carve3d";
import { canvasToPngBase64, svgToPngBase64 } from "./figurePng";
import { mountDotMatrix } from "./dotMatrixPainter";
import { figureSlug, isLinkKind, type FigureSpec } from "./figures";
import {
  FRAME_MESSAGE_TAG,
  MAX_FRAME_HEIGHT,
  MAX_HTML_SOURCE,
  MIN_FRAME_HEIGHT,
  buildFrameDocument,
  buildStandaloneDocument,
  hasInlineScript,
  postFigureTokens,
  readFigureTokens,
} from "./htmlFigure";
import { parseFlow, renderFlowSvg, resolveFlowPalette } from "./flowDiagram";
import {
  MAX_ZOOM,
  MIN_ZOOM,
  ZOOM_STEP,
  ZoomMemory,
  attachDiagramZoom,
  zoomPercent,
} from "./diagramZoom";
import { parseFileTarget, parseWebTarget, pathOf } from "./linkTarget";
import { expandSlots, hashSource, slotHost } from "./slotTokens";
import { sanitizeSvg } from "./svgSanitize";

export interface MountFiguresOptions {
  /** Stable identity of the reply, so a cached card is reused. */
  messageId: string;
  /**
   * Is this reply still streaming? A frame is a whole document, so the answer
   * decides *when* a dynamic figure may run — see `buildHtmlCard`.
   */
  streaming?: boolean;
}

/**
 * Session consent for running a fragment's script without a click.
 *
 * `sessionStorage` on purpose: it survives a reload but not a restart, so the
 * answer to "may this app run model-authored script while I read" is asked
 * again every time the app starts — the same question, asked once per session
 * instead of once per figure. The frame cannot read or write it (opaque
 * origin), and a figure that is refused never touches it.
 */
const AUTOPLAY_KEY = "figures.autoplayScripts";

function autoplayConsented(): boolean {
  try {
    return window.sessionStorage.getItem(AUTOPLAY_KEY) === "1";
  } catch {
    return false;
  }
}

function rememberAutoplayConsent(): void {
  try {
    window.sessionStorage.setItem(AUTOPLAY_KEY, "1");
  } catch {
    /* private mode: consent is then asked again on every figure */
  }
}

interface FigureHandle {
  element: HTMLElement;
  /** Called after the card is in the document (a size is measurable then). */
  activate: () => void;
  /** Base64 PNG of what the card currently shows (PDF export, save). */
  png: () => Promise<string>;
  save: () => Promise<boolean>;
  /** Release listeners when the card leaves the cache (a live frame has some). */
  dispose?: () => void;
  /**
   * Called just before a cached card is re-inserted into the tree. A frame
   * reloads when the element moves (that is how both engines behave), so any
   * counter that must not survive the move resets here — see `buildHtmlCard`.
   */
  beforeMount?: () => void;
}

/** Detached cards are reused until this bound; connected cards are never evicted. */
const MAX_CACHED = 48;

const cache = new Map<string, FigureHandle>();
/** Zoom levels outlive the card cache; see `ZoomMemory`. */
const zoomMemory = new ZoomMemory(MAX_CACHED);
const pendingDisposals = new Map<string, object>();

/**
 * Element → its save action, so "save all" can await the real save every card
 * already implements. Keyed by element, so a card that left the document takes
 * its entry with it.
 */
const savers = new WeakMap<HTMLElement, () => Promise<boolean>>();

/**
 * Let "save all figures" reach a card this module did not build.
 *
 * `mermaidDiagrams.ts` owns its renderer but not the save action, so it
 * registers the one it builds on the card frame — otherwise the message-level
 * button would quietly step over every diagram in a reply.
 */
export function registerFigureSave(element: HTMLElement, save: () => Promise<boolean>): void {
  savers.set(element, save);
}

function releaseHandle(key: string, handle: FigureHandle): void {
  if (cache.get(key) === handle) cache.delete(key);
  handle.dispose?.();
}

function destroyMessageHandles(messageId: string): void {
  const prefix = `${messageId}|`;
  for (const [key, handle] of [...cache]) {
    if (!key.startsWith(prefix)) continue;
    releaseHandle(key, handle);
    handle.element.remove();
  }
  // Placeholder phases are keyed by slot, not by cache key: a reply that leaves
  // the transcript takes its half-finished breaths with it.
  for (const key of [...breathOrigins.keys()]) {
    if (key.startsWith(prefix)) breathOrigins.delete(key);
  }
}

/** Release the imperatively mounted cards owned by one transcript message. */
export function disposeMessageFigures(messageId: string): void {
  pendingDisposals.delete(messageId);
  destroyMessageHandles(messageId);
}

export function retainMessageFigures(messageId: string): void {
  pendingDisposals.delete(messageId);
}

export function deferMessageFigureDisposal(messageId: string): void {
  const token = {};
  pendingDisposals.set(messageId, token);
  queueMicrotask(() => {
    if (pendingDisposals.get(messageId) !== token) return;
    pendingDisposals.delete(messageId);
    destroyMessageHandles(messageId);
  });
}

/** Slot marker for a figure card; `figures.ts` emits it, this module mounts it. */
const SLOT_OPTIONS = { marker: "\u2063F", className: "chat-figure-slot", datasetKey: "figureSlot" };

/** One interface token, read live — a drawing that bakes colours follows the theme. */
export function readToken(element: Element, name: string, fallback: string): string {
  const computed = window.getComputedStyle(element);
  return computed.getPropertyValue(name).trim() || fallback;
}

function readPalette(element: Element): CarvePalette {
  const computed = window.getComputedStyle(element);
  const read = (name: string, fallback: string) => computed.getPropertyValue(name).trim() || fallback;
  return {
    // The viewport's own fill: a saved PNG and a 3D canvas both continue the
    // sheet the drawing sits on instead of introducing a third surface.
    background: read("--c-surface", "#ffffff"),
    accent: read("--c-accent", "#38bdf8"),
    success: read("--c-success", "#1f8a3b"),
    warning: read("--c-warning", "#b07500"),
    danger: read("--c-danger", "#c0392b"),
    text: read("--c-text", "#0f172a"),
    muted: read("--c-muted", "#475569"),
    // Label sprites are drawn in the interface's typeface.
    font: computed.fontFamily || "system-ui, sans-serif",
  };
}

// ─── Theme following ────────────────────────────────────────────────────────
//
// A 3D figure bakes its colours into pixels, so a theme switch has to redraw
// it. One observer for the whole app; card disposal removes its callback.

const themeRedraws = new Set<() => void>();
let themeObserver: MutationObserver | null = null;

export function watchTheme(redraw: () => void): void {
  themeRedraws.add(redraw);
  if (themeObserver) return;
  themeObserver = new MutationObserver(() => {
    for (const callback of themeRedraws) {
      try {
        callback();
      } catch {
        /* one broken figure must not stop the others */
      }
    }
  });
  themeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme", "data-palette", "data-glass"],
  });
}

/** Drop a callback `watchTheme` registered (an editor that unmounted). */
export function unwatchTheme(redraw: () => void): void {
  themeRedraws.delete(redraw);
}

// ─── Card construction ──────────────────────────────────────────────────────

/** The five nodes a card is made of, before anything is drawn into them. */
export interface CardFrame {
  figure: HTMLElement;
  viewport: HTMLElement;
  title: HTMLElement;
  actions: HTMLElement;
  status: HTMLElement;
}

/**
 * The card skeleton every drawing shares: frame, viewport, caption bar with the
 * title on the left and the status line and actions on the right.
 *
 * `mermaidDiagrams.ts` builds its cards from this too, because a chart is a
 * chart whichever renderer drew it: the two must not drift apart in what a card
 * *is* — the same frame, the same status line, the same hover-revealed action.
 */
export function createCardFrame(kind: string, titleText: string): CardFrame {
  const figure = document.createElement("figure");
  figure.className = "chat-figure";
  figure.dataset.figureKind = kind;

  const viewport = document.createElement("div");
  viewport.className = "chat-figure-viewport";

  const bar = document.createElement("figcaption");
  bar.className = "chat-figure-bar";

  const title = document.createElement("span");
  title.className = "chat-figure-title";
  title.textContent = titleText;

  const status = document.createElement("span");
  status.className = "chat-figure-status";
  status.setAttribute("role", "status");
  // Once a figure is saved, its status line is the way to the folder. A link
  // card has no folder to offer, so its status line only says whether the click
  // worked — attaching the folder jump there would be a lie.
  if (!isLinkKind(kind)) {
    status.title = text("figure.openFolder");
    status.addEventListener("click", () => {
      if (status.dataset.state === "ok") void openFiguresDir();
    });
  }

  const actions = document.createElement("span");
  actions.className = "chat-figure-actions";

  bar.append(title, status, actions);
  figure.append(viewport, bar);
  figure.setAttribute("aria-label", title.textContent ?? "");
  return { figure, viewport, title, actions, status };
}

function buildCard(spec: FigureSpec, index: number): CardFrame {
  return createCardFrame(spec.kind, spec.title || text("figure.title", { index: index + 1 }));
}

export function addButton(
  parent: HTMLElement,
  label: string,
  className: string,
  onClick: () => void,
): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.className = `chat-figure-btn ${className}`;
  button.textContent = label;
  button.addEventListener("click", (event) => {
    event.preventDefault();
    event.stopPropagation();
    onClick();
  });
  parent.appendChild(button);
  return button;
}

/**
 * Put a 2D drawing under zoom and pan, and add the buttons for it.
 *
 * The SVG is wrapped in a stage `div` that carries the transform, for two
 * reasons: the SVG keeps its `viewBox` (so a saved PNG is still the whole
 * drawing, see `diagramZoom.ts`), and the inline `width` / `max-width` that
 * `fitDiagram` writes keep working unchanged on the SVG itself.
 *
 * `onZoom` is called after every view change, so a card can keep anything
 * derived from the level in step. The returned value is kept by the card and
 * handed a new SVG after a re-render (`rebind`).
 */
export function addZoomControls(
  parts: CardFrame,
  svg: SVGSVGElement,
  zoomKey?: string,
): { rebind: (svg: SVGSVGElement) => void; dispose: () => void } {
  const stage = document.createElement("div");
  stage.className = "chat-figure-stage";
  svg.replaceWith(stage);
  stage.appendChild(svg);
  /** Wrap a freshly rendered SVG in the stage again (a re-render replaced it). */
  const wrap = (next: SVGSVGElement): void => {
    if (next.parentElement === stage) return;
    next.replaceWith(stage);
    stage.replaceChildren(next);
  };

  // Appended in reading order, then moved in front of the save button as a
  // group, so the zoom controls sit left of the card's own action.
  const minus = addButton(parts.actions, "\u2212", "chat-figure-zoom-out", () => {
    zoom.step(1 / ZOOM_STEP);
  });
  const level = addButton(parts.actions, "100%", "chat-figure-zoom-level", () => {
    zoom.home();
  });
  const plus = addButton(parts.actions, "+", "chat-figure-zoom-in", () => {
    zoom.step(ZOOM_STEP);
  });
  parts.actions.prepend(minus, level, plus);

  const sync = (): void => {
    const percent = zoomPercent(zoom.zoom());
    level.textContent = `${percent}%`;
    level.setAttribute("aria-label", text("figure.zoomLevel", { percent }));
    level.title = text("figure.actualSize");
    minus.disabled = zoom.zoom() <= MIN_ZOOM;
    plus.disabled = zoom.zoom() >= MAX_ZOOM;
  };

  const zoom = attachDiagramZoom(
    { viewport: parts.viewport, stage, svg, wrap },
    {
      onChange: () => {
        sync();
        if (zoomKey) zoomMemory.write(zoomKey, zoom.zoom());
      },
      initial: { zoom: zoomKey ? zoomMemory.read(zoomKey) : 1 },
    },
  );
  sync();
  return { rebind: zoom.rebind, dispose: zoom.dispose };
}

/**
 * What a card shows when its source cannot be drawn.
 *
 * One line and a copy action, with the source behind a fold: the transcript is
 * a place to read, and a wall of markup that failed to parse is not. The text
 * stays one click away because it is the only way to see what went wrong.
 * Shared with `mermaidDiagrams.ts`, whose cards are the same card.
 */
export function showUnrenderable(
  figure: HTMLElement,
  viewport: HTMLElement,
  source: string,
  message: string = text("figure.unrenderable"),
): void {
  figure.dataset.figureState = "invalid";

  const block = document.createElement("div");
  block.className = "chat-figure-invalid";

  const line = document.createElement("p");
  line.className = "chat-figure-notice";
  line.textContent = message;

  const copy = document.createElement("button");
  copy.type = "button";
  copy.className = "chat-figure-btn chat-figure-copy";
  copy.textContent = text("figure.copySource");
  copy.addEventListener("click", (event) => {
    event.preventDefault();
    event.stopPropagation();
    void copySource(source);
    copy.textContent = text("common.copied");
    window.setTimeout(() => {
      copy.textContent = text("figure.copySource");
    }, 1200);
  });

  const fold = document.createElement("details");
  fold.className = "chat-figure-source-fold";
  const summary = document.createElement("summary");
  summary.textContent = text("figure.showSource");
  const pre = document.createElement("pre");
  pre.className = "hljs chat-figure-source";
  const code = document.createElement("code");
  code.textContent = source;
  pre.appendChild(code);
  fold.append(summary, pre);

  block.append(line, copy, fold);
  viewport.replaceChildren(block);
}

/** Clipboard the app's way: the Tauri plugin first, the web API as fallback. */
async function copySource(source: string): Promise<void> {
  try {
    await tauriWriteText(source);
    return;
  } catch {
    /* no Tauri behind the page: fall through to the web API */
  }
  try {
    await navigator.clipboard?.writeText(source);
  } catch {
    /* refused or unavailable: the fold still holds the text */
  }
}

/** The source would not draw: say so, and keep the markup folded away. */
function showSource(
  parts: CardFrame,
  source: string,
  reason: string,
  message?: string,
): void {
  console.warn(
    `[figures] ${parts.figure.dataset.figureKind ?? "figure"} not drawn (${reason})`,
  );
  showUnrenderable(parts.figure, parts.viewport, source, message);
}

/** Where a saved file lands, plus the failure message. Shared by every kind. */
export function saveStatus(
  parts: CardFrame,
  button: HTMLButtonElement,
  run: () => Promise<string>,
): Promise<boolean> {
  if (button.disabled) return Promise.resolve(false);
  button.disabled = true;
  const idle = button.textContent ?? "";
  button.textContent = text("figure.saving");
  parts.status.dataset.state = "";
  parts.status.textContent = "";
  return run()
    .then((path) => {
      parts.status.textContent = text("figure.saved", { path });
      parts.status.dataset.state = "ok";
      return true;
    })
    .catch(() => {
      parts.status.textContent = text("figure.saveFailed");
      parts.status.dataset.state = "error";
      return false;
    })
    .finally(() => {
      button.disabled = false;
      button.textContent = idle;
    });
}

/**
 * The save action every rasterised card shares: button state, status line and
 * the request that writes the file.
 *
 * `png` is called on the click rather than captured, because the card may have
 * re-rendered since it was built (a diagram after a theme switch, a flowchart
 * whose layout changed): what a save writes is what the card is showing.
 */
export function savePngAs(
  parts: CardFrame,
  button: HTMLButtonElement,
  id: string,
  png: () => Promise<string>,
): Promise<boolean> {
  return saveStatus(parts, button, async () => {
    const saved = await saveFigure({ id, pngBase64: await png() });
    return saved.path;
  });
}

const noop = () => {};

/**
 * A card with nothing to show — yet, or ever.
 *
 * `dispose` is for the placeholder: a pending card is rebuilt by the next
 * streamed token, and a breathing canvas left behind would keep a frame loop
 * alive for a card nobody can see.
 */
const unrenderable = (parts: CardFrame, dispose?: () => void): FigureHandle => ({
  element: parts.figure,
  activate: noop,
  png: async () => {
    throw new Error("figure is not renderable");
  },
  save: async () => false,
  dispose,
});

// ─── Placeholder ────────────────────────────────────────────────────────────

/**
 * The box a figure occupies before it is drawn.
 *
 * A card exists the moment its slot is mounted, but the drawing arrives later:
 * the source is still streaming, or the renderer behind it (three.js, dagre,
 * Mermaid, a sandboxed frame) has not been imported or has not run. What fills
 * that gap is one breathing matrix and a line of text, in a box already as tall
 * as the drawing — the transcript must not open a hole and then push the page
 * down when the picture lands.
 *
 * Three timings decide whether it is seen at all. A `pending` source shows at
 * once: that wait is the model's and lasts seconds, so there is nothing to
 * debounce. A `loading` render gets a grace, because the second figure of a kind
 * draws from an already-imported chunk and a 40 ms flash of "Rendering…" is
 * worse than nothing. And once the dots are up they stay for a dwell and leave
 * behind a fade, so the picture never appears to have blinked.
 *
 * The breath is keyed by *slot*, not by element: a pending card is rebuilt by
 * every streamed token, and each rebuild would otherwise start the animation
 * over — a breathing icon that never finishes an inhale.
 */
const PLACEHOLDER_DOTS = 26;
/** `loading` only: a render faster than this should not announce itself. */
const PLACEHOLDER_GRACE = 150;
/** Once the dots are up they stay up this long, so a fast render cannot blink. */
const PLACEHOLDER_DWELL = 240;
/** Matches the fade in `ChatMessage.css`; the box leaves when it ends. */
const PLACEHOLDER_FADE = 200;

/** `messageId|f<index>` → performance-clock stamp of the slot's first wait. */
const breathOrigins = new Map<string, number>();

interface PlaceholderOptions {
  /** Slot identity: a card rebuilt by the next token continues the same breath. */
  slotKey: string;
  /** Still streaming — the line says "drawing", not "rendering". */
  pending?: boolean;
  /** The viewport already holds the canvas or the frame: sit over it, do not size it. */
  overlay?: boolean;
}

export interface FigurePlaceholder {
  /** The drawing landed: hold for the dwell, then fade the dots out over it. */
  settle: () => void;
  /** Nothing will be drawn: take the box away now. */
  stop: () => void;
}

/**
 * Put the placeholder in `viewport` and return the two ways out of it.
 *
 * The box reserves its own height (see `ChatMessage.css`), so the card has its
 * final size from the first frame; `overlay` is for a card whose viewport
 * already has that size (a canvas, a frame) and only needs the dots on top.
 */
export function figurePlaceholder(
  viewport: HTMLElement,
  options: PlaceholderOptions,
): FigurePlaceholder {
  const box = document.createElement("div");
  box.className = "chat-figure-placeholder";
  box.dataset.state = "waiting";
  if (options.overlay) box.dataset.overlay = "1";

  const dots = document.createElement("canvas");
  dots.className = "dot-matrix chat-figure-placeholder-dots";
  dots.setAttribute("aria-hidden", "true");
  // The size before the painter runs: an unstyled canvas is 300×150, and the
  // box (and with it the whole card) would be that tall for a frame.
  dots.style.width = `${PLACEHOLDER_DOTS}px`;
  dots.style.height = `${PLACEHOLDER_DOTS}px`;

  const line = document.createElement("span");
  line.className = "chat-figure-placeholder-label";
  line.textContent = text(options.pending ? "figure.drawing" : "figure.rendering");

  box.append(dots, line);
  viewport.append(box);

  let paint: (() => void) | null = null;
  let shownAt = 0;
  let grace = 0;
  let exit = 0;
  let settled = false;
  let stopped = false;

  const showDots = (): void => {
    if (stopped || paint || !box.isConnected) return;
    const origin = breathOrigins.get(options.slotKey) ?? performance.now();
    breathOrigins.set(options.slotKey, origin);
    shownAt = performance.now();
    box.dataset.state = "showing";
    // The canvas is in the document by now, which is the moment the painter can
    // read its inks: a detached node inherits no tokens.
    paint = mountDotMatrix(dots, {
      pattern: "breathe",
      size: PLACEHOLDER_DOTS,
      speed: 0.8,
      glow: 0.8,
      origin,
    });
  };

  const drop = (): void => {
    window.clearTimeout(grace);
    window.clearTimeout(exit);
    paint?.();
    paint = null;
    box.remove();
  };

  // A card is built detached and inserted by its mounter afterwards, so the
  // dots wait for that insertion — the painter reads its inks through the
  // element's ancestors. A microtask is the end of this task: one frame later
  // at most, and never a visible wait.
  if (options.pending) queueMicrotask(showDots);
  else grace = window.setTimeout(showDots, PLACEHOLDER_GRACE);

  const settle = (): void => {
    if (settled || stopped) return;
    settled = true;
    // The drawing is here: this slot's next figure starts a fresh breath.
    breathOrigins.delete(options.slotKey);
    window.clearTimeout(grace);
    if (!paint) {
      // The render beat the grace, so nothing was ever shown to fade out.
      drop();
      return;
    }
    // Back over the drawing the caller has just put in the viewport: the dots
    // leave on top of the picture instead of vanishing a frame early.
    viewport.append(box);
    box.dataset.overlay = "1";
    void box.offsetHeight; // lay out at full opacity before the fade starts
    exit = window.setTimeout(() => {
      box.dataset.state = "done";
      exit = window.setTimeout(drop, PLACEHOLDER_FADE);
    }, Math.max(0, shownAt + PLACEHOLDER_DWELL - performance.now()));
  };

  const stop = (): void => {
    if (stopped) return;
    stopped = true;
    // The origin stays: this slot may be rebuilt by the next streamed token.
    drop();
  };

  return { settle, stop };
}

function buildSvgCard(spec: FigureSpec, index: number, slotKey: string): FigureHandle {
  const parts = buildCard(spec, index);

  if (spec.pending) {
    parts.figure.dataset.figureState = "pending";
    const placeholder = figurePlaceholder(parts.viewport, { slotKey, pending: true });
    return unrenderable(parts, placeholder.stop);
  }

  const markup = sanitizeSvg(spec.source);
  if (markup) parts.viewport.innerHTML = markup;
  const svg = parts.viewport.querySelector<SVGSVGElement>("svg");
  if (!svg) {
    showSource(parts, spec.source, "sanitised markup held no svg");
    return unrenderable(parts);
  }

  svg.classList.add("chat-figure-svg");
  svg.setAttribute("role", "img");
  svg.setAttribute("aria-label", parts.figure.getAttribute("aria-label") ?? "");
  // Fill the card width; the viewBox keeps the drawing's aspect ratio.
  svg.removeAttribute("height");
  svg.setAttribute("width", "100%");
  addZoomControls(parts, svg, hashSource(spec.source));
  parts.figure.dataset.figureState = "ready";

  const png = (): Promise<string> =>
    svgToPngBase64(svg, { background: readPalette(parts.figure).background });

  const button = addButton(parts.actions, text("figure.save"), "chat-figure-save", () => {
    void save();
  });

  const save = (): Promise<boolean> => savePngAs(parts, button, figureSlug(spec, index), png);

  return { element: parts.figure, activate: noop, png, save };
}

function buildCarveCard(spec: FigureSpec, index: number, slotKey: string): FigureHandle {
  const parts = buildCard(spec, index);

  if (spec.pending) {
    parts.figure.dataset.figureState = "pending";
    const placeholder = figurePlaceholder(parts.viewport, { slotKey, pending: true });
    return unrenderable(parts, placeholder.stop);
  }

  const scene: CarveScene | null = parseCarve(spec.source);
  if (!scene) {
    showSource(parts, spec.source, "scene did not parse");
    return unrenderable(parts);
  }

  parts.figure.dataset.figureState = "loading";
  const canvas = document.createElement("canvas");
  canvas.className = "chat-figure-canvas";
  // Fixed 16:10 backing store until the first frame: the card must not resize
  // while a scene is still loading three.js.
  canvas.width = 640;
  canvas.height = 400;
  parts.viewport.replaceChildren(canvas);
  // The canvas already holds the box (16:10), so the dots sit over its blank
  // pixels instead of sizing anything; the first frame fades them out.
  const placeholder = figurePlaceholder(parts.viewport, { slotKey, overlay: true });

  const home = defaultView(scene);
  const view: CarveView = { ...home };
  let palette: CarvePalette | null = null;
  let ready = false;
  let drawnWidth = 0;
  let busy = false;
  let queued = false;
  let frame = 0;
  let disposed = false;
  let endDrag: (() => void) | null = null;

  const draw = async (): Promise<void> => {
    if (disposed) return;
    if (busy) {
      queued = true;
      return;
    }
    busy = true;
    queued = false;
    try {
      const width = Math.round(canvas.clientWidth || 640);
      const nextWidth = Math.max(2, width);
      const nextHeight = Math.max(2, Math.round(width * 0.625));
      if (canvas.width !== nextWidth) canvas.width = nextWidth;
      if (canvas.height !== nextHeight) canvas.height = nextHeight;
      if (canvas.parentNode !== parts.viewport) parts.viewport.replaceChildren(canvas);
      palette ??= readPalette(parts.figure);
      const ok = await renderCarve(canvas, scene, view, palette);
      if (disposed) {
        disposeCarve(scene);
        return;
      }
      ready = ok;
      drawnWidth = ok ? width : 0;
      parts.figure.dataset.figureState = ok ? "ready" : "error";
      if (ok) {
        parts.viewport.removeAttribute("title");
        placeholder.settle();
      } else {
        parts.viewport.title = text("figure.webglUnavailable");
        placeholder.stop();
      }
    } catch (error) {
      if (disposed) return;
      ready = false;
      drawnWidth = 0;
      placeholder.stop();
      showSource(parts, spec.source, String(error));
    } finally {
      busy = false;
      if (queued && !disposed) {
        queued = false;
        scheduleDraw();
      }
    }
  };

  const scheduleDraw = (): void => {
    if (disposed) return;
    queued = true;
    if (busy || frame !== 0) return;
    frame = window.requestAnimationFrame(() => {
      frame = 0;
      void draw();
    });
  };

  const redraw = () => {
    if (disposed || !parts.figure.isConnected) return;
    palette = readPalette(parts.figure);
    scheduleDraw();
  };

  // Orbit by dragging. No wheel zoom on purpose: the transcript scrolls with
  // the wheel, and swallowing it inside a reply is worse than a missing zoom.
  canvas.addEventListener("pointerdown", (event) => {
    if (disposed || event.button !== 0) return;
    endDrag?.();
    const startX = event.clientX;
    const startY = event.clientY;
    const startYaw = view.yaw;
    const startPitch = view.pitch;
    canvas.setPointerCapture(event.pointerId);
    const move = (moveEvent: PointerEvent) => {
      view.yaw = startYaw - (moveEvent.clientX - startX) * 0.45;
      view.pitch = Math.max(-89, Math.min(89, startPitch + (moveEvent.clientY - startY) * 0.35));
      scheduleDraw();
    };
    const end = () => {
      canvas.removeEventListener("pointermove", move);
      canvas.removeEventListener("pointerup", end);
      canvas.removeEventListener("pointercancel", end);
      if (canvas.hasPointerCapture(event.pointerId)) canvas.releasePointerCapture(event.pointerId);
      if (endDrag === end) endDrag = null;
    };
    canvas.addEventListener("pointermove", move);
    canvas.addEventListener("pointerup", end);
    canvas.addEventListener("pointercancel", end);
    endDrag = end;
  });

  addButton(parts.actions, text("figure.resetView"), "chat-figure-reset", () => {
    view.yaw = home.yaw;
    view.pitch = home.pitch;
    view.zoom = home.zoom;
    redraw();
  });

  const button = addButton(parts.actions, text("figure.save"), "chat-figure-save", () => {
    void save();
  });

  const png = async (): Promise<string> => {
    if (!ready) throw new Error("figure is still rendering");
    return canvasToPngBase64(canvas);
  };

  const save = (): Promise<boolean> => savePngAs(parts, button, figureSlug(spec, index), png);

  watchTheme(redraw);

  return {
    element: parts.figure,
    activate: () => {
      if (!ready || Math.abs(canvas.clientWidth - drawnWidth) > 8) scheduleDraw();
    },
    png,
    save,
    dispose: () => {
      if (disposed) return;
      disposed = true;
      placeholder.stop();
      if (frame !== 0) window.cancelAnimationFrame(frame);
      frame = 0;
      queued = false;
      endDrag?.();
      endDrag = null;
      themeRedraws.delete(redraw);
      disposeCarve(scene);
    },
  };
}

/**
 * A flow figure: the declarative flowchart (spec and renderer in
 * `flowDiagram.ts`).
 *
 * The card work is the svg card's — a themed, rasterisable inline SVG with a
 * save button — plus two differences: the render is asynchronous (dagre is a
 * lazy chunk, imported on the first flow figure), and a graph wider than the
 * card scrolls sideways instead of shrinking to an illegible strip (the
 * mermaid behaviour). Colours are baked into the SVG, so a theme switch
 * re-renders rather than re-styles.
 */
function buildFlowCard(spec: FigureSpec, index: number, slotKey: string): FigureHandle {
  const parts = buildCard(spec, index);

  if (spec.pending) {
    parts.figure.dataset.figureState = "pending";
    const placeholder = figurePlaceholder(parts.viewport, { slotKey, pending: true });
    return unrenderable(parts, placeholder.stop);
  }

  const parsed = parseFlow(spec.source);
  if (!parsed) {
    showSource(parts, spec.source, "flowchart did not parse");
    return unrenderable(parts);
  }

  const caption = spec.title || text("figure.title", { index: index + 1 });

  const button = addButton(parts.actions, text("figure.save"), "chat-figure-save", () => {
    void save();
  });

  const png = async (): Promise<string> => {
    const svg = parts.viewport.querySelector<SVGSVGElement>("svg");
    if (!svg) throw new Error("figure is not drawn yet");
    return svgToPngBase64(svg, { background: readPalette(parts.figure).background });
  };

  const save = (): Promise<boolean> => savePngAs(parts, button, figureSlug(spec, index), png);

  // dagre is a lazy chunk, so the first flowchart of a session waits on the
  // network; the box is held from now on (the card must not open a hole).
  const placeholder = figurePlaceholder(parts.viewport, { slotKey });

  let busy = false;
  let queued = false;
  let disposed = false;
  /** Zoom state outlives the SVG node: a theme switch re-renders it. */
  let zoom: { rebind: (svg: SVGSVGElement) => void; dispose: () => void } | null = null;

  const paint = (): void => {
    if (disposed) return;
    if (busy) {
      queued = true;
      return;
    }
    busy = true;
    // Undrawn until the layout resolves. A theme redraw keeps the finished
    // chart on screen, so the card only says "loading" when it has nothing.
    if (!parts.viewport.querySelector("svg")) parts.figure.dataset.figureState = "loading";
    void renderFlowSvg(parsed, resolveFlowPalette(parts.figure), caption)
      .then((svg) => {
        if (disposed) return;
        // A spec that parsed but did not lay out shows its source, like a
        // scene that parsed but drew nothing.
        if (!svg) {
          placeholder.stop();
          showSource(parts, spec.source, "layout produced no svg");
          return;
        }
        svg.classList.add("chat-figure-svg");
        parts.viewport.replaceChildren(svg);
        fitFlowDiagram(svg, parts.viewport, parts.figure);
        if (zoom) zoom.rebind(svg);
        else zoom = addZoomControls(parts, svg, hashSource(spec.source));
        parts.figure.dataset.figureState = "ready";
        placeholder.settle();
      })
      .catch((error: unknown) => {
        if (disposed) return;
        placeholder.stop();
        showSource(parts, spec.source, String(error));
      })
      .finally(() => {
        busy = false;
        if (queued && !disposed) {
          queued = false;
          paint();
        }
      });
  };

  const redraw = () => {
    if (disposed || !parts.figure.isConnected) return;
    paint();
  };

  watchTheme(redraw);
  paint();

  return {
    element: parts.figure,
    activate: noop,
    png,
    save,
    dispose: () => {
      disposed = true;
      placeholder.stop();
      themeRedraws.delete(redraw);
      zoom?.dispose();
    },
  };
}

/**
 * Keep a flow graph at natural width past ~2.5× the card (it would otherwise
 * scale to an illegible strip) and let the card scroll sideways — the rule the
 * mermaid card applies. Its copy lives in `mermaidDiagrams.ts` because
 * importing it here would be a cycle: it imports this module's theme watcher.
 */
function fitFlowDiagram(svg: SVGSVGElement, viewport: HTMLElement, figure: HTMLElement): void {
  const viewBox = (svg.getAttribute("viewBox") ?? "").split(/[\s,]+/).map(Number);
  const natural = viewBox.length === 4 && Number.isFinite(viewBox[2]) ? viewBox[2] : 0;
  // `clientWidth` includes the viewport's 12px padding on both sides.
  const room = viewport.clientWidth - 24;
  if (natural <= 0 || room <= 0 || natural <= room * 2.5) {
    delete figure.dataset.diagramFit;
    svg.style.removeProperty("width");
    // Never upscale: a three-node chart blown up 3× to the card width looks
    // like clip art. `max-width` at natural size keeps small charts tidy and
    // still lets a wide one shrink to fit (the mermaid rule).
    if (natural > 0) svg.style.maxWidth = `${Math.round(natural)}px`;
    return;
  }
  figure.dataset.diagramFit = "scroll";
  svg.style.width = `${Math.round(natural)}px`;
  svg.style.maxWidth = "none";
}

/** Where a link card sends the user, once it is known to be usable. */
type Destination =
  | {
      ok: true;
      /** The line the card leads with: a host, or a file name. */
      headline: string;
      /** What follows it: the path under that host, or the folder. */
      detail: string;
      open: () => Promise<void>;
      /** File cards only: select the entry in the file manager. */
      reveal?: () => Promise<void>;
    }
  | { ok: false; reason: string };

function webDestination(source: string): Destination {
  const target = parseWebTarget(source);
  if (!target.ok) return target;
  return {
    ok: true,
    headline: target.host,
    detail: pathOf(target.url),
    open: () => openWebTarget(target.url),
  };
}

function fileDestination(source: string): Destination {
  const target = parseFileTarget(source);
  if (!target.ok) return target;
  return {
    ok: true,
    headline: target.name,
    detail: target.folder,
    open: () => openWorkspaceTarget(target.path, "open"),
    reveal: () => openWorkspaceTarget(target.path, "reveal"),
  };
}

/**
 * A card that hands a destination to the OS: the browser for a URL, the default
 * app (or the file manager) for a workspace file.
 *
 * The click is the whole point. The destination was written by the model while
 * the user was reading, so nothing here opens on its own — an auto-opening tab
 * would be a navigation the user never asked for. The card leads with the host
 * (or the file name) and shows the address underneath, so a friendly prefix
 * cannot hide where the click really goes.
 */
function buildLinkCard(spec: FigureSpec, index: number): FigureHandle {
  const parts = buildCard(spec, index);
  const web = spec.kind === "webbrowse";

  if (spec.pending) {
    // Still streaming: the address may be half-written, so there is nothing to
    // open yet — the card shows the pen like every other unfinished figure.
    parts.figure.dataset.figureState = "pending";
    parts.viewport.textContent = text("figure.drawing");
    return unrenderable(parts);
  }

  const target = web ? webDestination(spec.source) : fileDestination(spec.source);
  if (!target.ok) {
    showSource(
      parts,
      spec.source,
      `unusable destination (${target.reason})`,
      web ? text("figure.linkInvalid") : text("figure.pathInvalid"),
    );
    return unrenderable(parts);
  }

  parts.figure.dataset.figureState = "ready";
  // A caption from the model wins; otherwise the destination says more than
  // "Figure 3" ever could.
  parts.title.textContent = spec.title || target.headline;
  // `buildCard` labelled the card before the destination was known.
  parts.figure.setAttribute("aria-label", parts.title.textContent ?? "");

  const openTarget = (mode: "open" | "reveal"): void => {
    const run = mode === "reveal" && target.reveal ? target.reveal : target.open;
    parts.status.dataset.state = "";
    parts.status.textContent = text("figure.opening");
    void run()
      .then(() => {
        parts.status.textContent = text("figure.opened");
        parts.status.dataset.state = "ok";
      })
      .catch((error: unknown) => {
        console.error("[figures] opening a card destination failed", error);
        parts.status.textContent = text("figure.openFailed");
        parts.status.dataset.state = "error";
      });
  };

  // The viewport is the button: the address *is* the content, so one hit area
  // beats a small caption button beside it.
  const primary = document.createElement("button");
  primary.type = "button";
  primary.className = "chat-figure-link";
  primary.title = `${target.headline}${target.detail}`;
  const headline = document.createElement("span");
  headline.className = "chat-figure-link-headline";
  headline.textContent = target.headline;
  primary.appendChild(headline);
  if (target.detail) {
    const detail = document.createElement("span");
    detail.className = "chat-figure-link-detail";
    detail.textContent = target.detail;
    primary.appendChild(detail);
  }
  primary.addEventListener("click", () => openTarget("open"));
  parts.viewport.replaceChildren(primary);

  addButton(parts.actions, text("figure.open"), "chat-figure-open", () => openTarget("open"));
  if (target.reveal) {
    addButton(parts.actions, text("figure.reveal"), "chat-figure-reveal", () =>
      openTarget("reveal"),
    );
  }

  return {
    element: parts.figure,
    activate: noop,
    // Nothing to rasterise: the card is an address, not a drawing. `png()` is
    // only reached through "save", which this card does not offer.
    png: async () => {
      throw new Error("a link card has no image");
    },
    save: async () => false,
  };
}

/**
 * A dynamic figure: one sandboxed frame holding the model's HTML5 fragment.
 *
 * The frame is the boundary (see `htmlFigure.ts`), so nothing here sanitises
 * the markup — it runs in an opaque origin instead. Two things cross back: the
 * height the wrapper reports, and nothing else. `event.source` is checked on
 * every message, so one card's reporter cannot resize another reply's drawing.
 *
 * There is no PNG: an animation has no single frame, and a cross-origin frame
 * cannot be rasterised from here anyway. The save action writes the fragment as
 * a standalone `.html`, tokens baked — which is what a dynamic figure *is*.
 *
 * A fragment that cannot run script starts on mount — markup, CSS and SVG
 * animation cannot block the thread they share with the transcript. A fragment
 * that can needs one answer first, because on WebKitGTK *and* Chromium a
 * sandboxed frame shares the web process with the transcript: one
 * `while (true) {}` freezes the whole window, and no watchdog can end it because
 * the watchdog runs on the frozen thread (measured in both: a 2 s loop leaves a
 * 2 s hole in the parent's 50 ms timer). So the tiers are: CSS runs, script
 * waits for a click — or for the session consent a click records (`AUTOPLAY_KEY`
 * above). The gate also keeps the one hole CSP cannot close (`loads` below)
 * behind the same click.
 */
function buildHtmlCard(
  spec: FigureSpec,
  index: number,
  options: MountFiguresOptions,
): FigureHandle {
  const parts = buildCard(spec, index);
  const slotKey = `${options.messageId}|f${index}`;

  if (spec.pending) {
    parts.figure.dataset.figureState = "pending";
    const placeholder = figurePlaceholder(parts.viewport, { slotKey, pending: true });
    return unrenderable(parts, placeholder.stop);
  }

  if (!spec.source.trim() || spec.source.length > MAX_HTML_SOURCE) {
    // Too large is not "broken": the source is intact and worth keeping, so the
    // card states why it did not run and leaves the markup a click away.
    showSource(parts, spec.source, "html fragment too large", text("figure.htmlTooLarge"));
    return unrenderable(parts);
  }

  const tokens = () => readFigureTokens(parts.figure);
  const caption = spec.title || text("figure.title", { index: index + 1 });

  const button = addButton(parts.actions, text("figure.saveHtml"), "chat-figure-save", () => {
    void save();
  });

  const save = (): Promise<boolean> =>
    saveStatus(parts, button, async () => {
      const saved = await saveFigureHtml({
        id: figureSlug(spec, index),
        html: buildStandaloneDocument(spec.source, tokens(), caption),
      });
      return saved.path;
    });

  let frame: HTMLIFrameElement | null = null;
  let stopMessages: (() => void) | null = null;
  let disposed = false;
  // Load count of the live frame. Reset when the frame document starts and when
  // the card is re-inserted (a move reloads the document without the fragment
  // navigating), so exactly one load is the document this card wrote.
  let loadCount = 0;
  /** The dots over the frame's first box, until its document has loaded. */
  let placeholder: FigurePlaceholder | null = null;

  // ── The gate ──
  const poster = document.createElement("div");
  poster.className = "chat-figure-poster";

  const glyph = document.createElement("span");
  glyph.className = "chat-figure-poster-glyph";
  glyph.setAttribute("aria-hidden", "true");
  glyph.textContent = "▶";

  const label = document.createElement("span");
  label.className = "chat-figure-poster-label";

  const hint = document.createElement("span");
  hint.className = "chat-figure-poster-hint";

  const playButton = document.createElement("button");
  playButton.type = "button";
  playButton.className = "chat-figure-poster-play";
  playButton.append(glyph, label);

  const rememberButton = document.createElement("button");
  rememberButton.type = "button";
  rememberButton.className = "chat-figure-poster-remember";

  poster.append(playButton, hint, rememberButton);

  const showPoster = (): void => {
    // Mid-stream the frame would be reloaded by every commit (a commit replaces
    // the subtree, and a re-inserted frame starts over), so the card holds the
    // figure until the last commit; only then does the click become the gate.
    const waiting = Boolean(options.streaming);
    poster.dataset.mode = waiting ? "waiting" : "ready";
    playButton.disabled = waiting;
    rememberButton.disabled = waiting;
    label.textContent = text(options.streaming ? "figure.playsWhenDone" : "figure.playDynamic");
    hint.textContent = text("figure.sandboxHint");
    rememberButton.textContent = text("figure.rememberSession");
    parts.figure.dataset.figureState = options.streaming ? "deferred" : "gate";
    parts.viewport.replaceChildren(poster);
  };

  /** Drop the frame and say why: the figure left the document it was given. */
  const closeFrame = (notice: string): void => {
    placeholder?.stop();
    placeholder = null;
    stopMessages?.();
    stopMessages = null;
    frame = null;
    parts.figure.dataset.figureState = "blocked";
    const line = document.createElement("p");
    line.className = "chat-figure-notice";
    line.textContent = notice;
    parts.viewport.replaceChildren(line);
    parts.status.dataset.state = "error";
    parts.status.textContent = notice;
  };

  const play = (): void => {
    if (disposed || frame || options.streaming) return;
    parts.figure.dataset.figureState = "loading";

    const element = document.createElement("iframe");
    element.className = "chat-figure-frame";
    // `allow-scripts` and *only* that: without `allow-same-origin` the frame gets
    // an opaque origin, so it cannot read the transcript, the app's storage or its
    // cookies, and it cannot navigate the top window.
    element.setAttribute("sandbox", "allow-scripts");
    element.setAttribute("referrerpolicy", "no-referrer");
    element.setAttribute("title", parts.figure.getAttribute("aria-label") ?? "");
    // A height before the first report, so the card does not jump when the
    // fragment arrives with a different idea of its own size.
    element.style.height = `${MIN_FRAME_HEIGHT + 80}px`;
    frame = element;

    const onMessage = (event: MessageEvent) => {
      if (event.source !== element.contentWindow) return;
      const data = event.data as { htmlFig?: number; height?: number } | null;
      if (!data || data.htmlFig !== FRAME_MESSAGE_TAG || typeof data.height !== "number") return;
      if (!Number.isFinite(data.height)) return;
      const height = Math.min(
        MAX_FRAME_HEIGHT,
        Math.max(MIN_FRAME_HEIGHT, Math.round(data.height)),
      );
      element.style.height = `${height}px`;
    };
    window.addEventListener("message", onMessage);
    stopMessages = () => window.removeEventListener("message", onMessage);

    // `srcdoc` is set *before* insertion, and before the load counter starts: an
    // empty frame inserted first commits `about:blank` and fires that commit's
    // load, which the navigation guard below would read as the fragment leaving
    // the document one step early.
    element.srcdoc = buildFrameDocument(spec.source, tokens());
    loadCount = 0;

    // `default-src 'none'` refuses every request the fragment makes, but it does
    // not govern navigation — and a navigation *is* a request, with the URL as
    // the payload. The sandbox still applies to the document that arrives, so the
    // figure cannot escape; the point of counting loads is to stop the request
    // and to not draw an outside page inside a reply. One load is the document
    // this card wrote, a second one is the fragment leaving it.
    element.addEventListener("load", () => {
      if (disposed) return;
      loadCount += 1;
      if (loadCount === 1) {
        parts.figure.dataset.figureState = "ready";
        placeholder?.settle();
        return;
      }
      closeFrame(text("figure.navigatedAway"));
    });

    parts.viewport.replaceChildren(element);
    // The frame paints nothing until its document loads and it already holds
    // the box, so the dots sit over it.
    placeholder = figurePlaceholder(parts.viewport, { slotKey, overlay: true });
  };

  poster.addEventListener("click", play);

  rememberButton.addEventListener("click", () => {
    rememberAutoplayConsent();
    play();
  });

  // A theme switch re-sends the tokens instead of rewriting `srcdoc`: the
  // animation keeps its place, which a rebuild would throw away.
  const redraw = () => {
    if (disposed || !parts.figure.isConnected) return;
    if (frame) postFigureTokens(frame, tokens());
  };
  watchTheme(redraw);

  // Tiered start: markup/CSS animation cannot hang the thread it shares with
  // the transcript, so it runs on the settle commit; script waits for one
  // answer — a click, or the session consent a click recorded. Mid-stream even
  // a safe frame waits, because every commit would reload it.
  const gated = hasInlineScript(spec.source) && !autoplayConsented();
  if (!options.streaming && !gated) play();
  else showPoster();

  return {
    element: parts.figure,
    activate: noop,
    png: async () => {
      throw new Error("a dynamic figure has no single frame");
    },
    save,
    dispose: () => {
      if (disposed) return;
      disposed = true;
      placeholder?.stop();
      placeholder = null;
      stopMessages?.();
      stopMessages = null;
      themeRedraws.delete(redraw);
    },
    beforeMount: () => {
      loadCount = 0;
      // Consent may have arrived after this card was built — the remember click
      // of another figure. A gate that is no longer needed lifts at the next
      // rebuild of this reply; a card the guard blocked stays blocked.
      if (parts.figure.dataset.figureState === "gate" && !options.streaming && autoplayConsented()) {
        play();
      }
    },
  };
}

// ─── Slot expansion and mounting ────────────────────────────────────────────

function prune(messageId: string, live: Set<string>): void {
  const prefix = `${messageId}|`;
  for (const [key, handle] of [...cache]) {
    if (key.startsWith(prefix) && !live.has(key)) releaseHandle(key, handle);
  }
  for (const [key, handle] of [...cache]) {
    if (cache.size <= MAX_CACHED) break;
    if (!handle.element.isConnected) releaseHandle(key, handle);
  }
}

/**
 * Swap every figure slot of `root` for its card.
 *
 * Called right after `innerHTML` is committed, before paint.
 */
/**
 * The cache key of one figure card.
 *
 * The source is part of it: an unfinished figure is a new version on every
 * token and must be rebuilt, while a finished one keeps its canvas, its orbit
 * angle and its "saved" line across rebuilds. The streaming flag is part of it
 * too: a dynamic figure mounts differently before and after the reply settles
 * (`buildHtmlCard`), so the settle commit must build a card rather than reuse
 * the deferred one.
 */
function figureKey(spec: FigureSpec, index: number, options: MountFiguresOptions): string {
  return `${options.messageId}|${index}|${options.streaming ? "s" : "c"}|${hashSource(
    `${spec.kind}\u0000${spec.title}\u0000${spec.pending ? "1" : "0"}\u0000${spec.source}`,
  )}`;
}

export function mountFigures(
  root: HTMLElement,
  figures: FigureSpec[],
  options: MountFiguresOptions,
): void {
  retainMessageFigures(options.messageId);
  if (figures.length === 0) {
    destroyMessageHandles(options.messageId);
    return;
  }
  const slots = expandSlots(root, SLOT_OPTIONS);
  if (slots.length === 0) return;

  // Every figure this render produced stays live — not only the one whose
  // placeholder is still a placeholder. The body is written block by block
  // while a reply streams (`utils/replyBlocks.ts`), so a card mounted by an
  // earlier flush has already consumed its slot; pruning by "slots still
  // present" would release a canvas that is still on screen.
  const live = new Set<string>();
  for (let index = 0; index < figures.length; index += 1) {
    const spec = figures[index];
    if (spec) live.add(figureKey(spec, index, options));
  }
  for (const slot of slots) {
    const index = Number.parseInt(slot.dataset.figureSlot ?? "", 10);
    const spec = figures[index];
    if (!spec) {
      slot.remove();
      continue;
    }
    const key = figureKey(spec, index, options);
    let handle = cache.get(key);
    if (!handle) {
      // The slot's identity, not the card's: a placeholder keeps the same
      // breath across the rebuild every streamed token causes.
      const slotKey = `${options.messageId}|f${index}`;
      if (spec.kind === "carve") handle = buildCarveCard(spec, index, slotKey);
      else if (spec.kind === "html-fig") handle = buildHtmlCard(spec, index, options);
      else if (spec.kind === "flow") handle = buildFlowCard(spec, index, slotKey);
      else if (isLinkKind(spec.kind)) handle = buildLinkCard(spec, index);
      else handle = buildSvgCard(spec, index, slotKey);
      cache.set(key, handle);
    }
    registerFigureSave(handle.element, handle.save);
    // A re-inserted iframe reloads its document (both engines), so a card that
    // carries a live frame gets its load counter back to zero first: the reload
    // is not the fragment navigating away, it is the frame starting over.
    handle.beforeMount?.();
    slotHost(slot).replaceWith(handle.element);
    handle.activate();
  }
  prune(options.messageId, live);
}

/**
 * Save every figure of a reply, in reading order.
 *
 * Each card's save button is the single implementation of a save, so this
 * walks the mounted cards instead of duplicating the rasterisation path — and
 * because `mermaidDiagrams.ts` registers through `registerFigureSave`, the same
 * walk covers a reply's diagrams too.
 */
export async function saveAllFigures(root: HTMLElement): Promise<number> {
  let saved = 0;
  for (const card of Array.from(root.querySelectorAll<HTMLElement>(".chat-figure"))) {
    const save = savers.get(card);
    if (!save) continue;
    if (await save()) saved += 1;
  }
  return saved;
}
