// DOM painters for the three independent visual dimensions and the chat
// background photo. No React here: `App` calls them from effects and config
// handlers, and the token blocks in `src/App.css` read what they write.
//
// Extracted from `App.tsx` unchanged.

import { setWindowVibrancy } from "../api";
import type { GlassEffect, Palette, ThemeMode } from "../types";

/** Every palette id that has a token block in `src/App.css`. */
export const PALETTE_IDS: Palette[] = ["default", "cream", "macaron"];

export function isPalette(value: unknown): value is Palette {
  return PALETTE_IDS.includes(value as Palette);
}

/**
 * Map a persisted palette onto the schemes this build ships.
 *
 * `sakura` was removed; an old `localStorage` cache or a config written by an
 * earlier version can still name it. Anything unknown falls back to `default`,
 * so `<html data-palette>` never selects a token block that does not exist.
 */
export function normalizePalette(palette: Palette | undefined): Palette {
  return isPalette(palette) ? palette : "default";
}

/**
 * Paint the current theme + palette on `<html>`.
 *
 * The two are independent dimensions: `data-theme` resolves the light /
 * dark half (with `auto` following the OS), `data-palette` selects the
 * colour scheme. Both are read by the token blocks in `src/App.css`.
 */
export function applyTheme(theme: ThemeMode | undefined, palette: Palette | undefined) {
  const prefersDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
  const resolved = theme === "dark" || (theme !== "light" && prefersDark) ? "dark" : "light";
  const resolvedPalette = normalizePalette(palette);
  document.documentElement.setAttribute("data-theme", resolved);
  document.documentElement.setAttribute("data-palette", resolvedPalette);
  // First-paint cache: the inline script in `index.html` applies this before
  // any stylesheet is parsed, so a dark launch never paints the light default
  // for a frame. The real config still arrives over IPC and wins; storage
  // being unavailable (private mode) only costs the script one boot.
  try {
    window.localStorage.setItem(
      "ai-chat.theme",
      JSON.stringify({ mode: theme ?? "auto", palette: resolvedPalette }),
    );
  } catch {
    // Ignore: the boot script then falls back to the OS colour scheme.
  }
  // Mica's light / dark variant is a native flag, not a CSS token, so a theme
  // change re-applies the backdrop the vibrancy switch already asked for.
  if (document.documentElement.hasAttribute("data-vibrancy")) {
    applyWindowVibrancy(currentGlassEffect(), resolved === "dark");
  }
}

/** Every glass level that has a `[data-glass="…"]` block in `src/App.css`. */
export function isGlassLevel(value: unknown): value is GlassEffect {
  return value === "off" || value === "subtle" || value === "standard" || value === "strong";
}

/**
 * Unset / unknown glass reads as `off` — the opaque, filter-free level.
 *
 * The one place that maps a config value onto `data-glass`: the card window
 * and the plugin manager paint from the same config and must not each keep a
 * copy of the list (`standard` was missing from both, so the default level
 * silently painted the card at `off`).
 */
export function normalizeGlass(glass: GlassEffect | undefined): GlassEffect {
  return isGlassLevel(glass) ? glass : "off";
}

/**
 * The glass level currently painted on `<html>`.
 *
 * Anything unset reads as `off`: that is the default level now (`:root` in
 * `App.css` carries it, so the first paint before the config arrives is
 * already the opaque, filter-free one).
 */
export function currentGlassEffect(): GlassEffect {
  const level = document.documentElement.getAttribute("data-glass");
  return isGlassLevel(level) ? level : "off";
}

/**
 * Ask the backend for the window-level backdrop behind a glass level and record
 * what it managed to apply.
 *
 * `data-vibrancy` is written only when the native call succeeded, so a failure
 * (Linux, a Windows build without Mica/Acrylic) never leaves a transparent
 * window over a raw desktop. That case gets `data-glass-fallback` instead: the
 * same glass, with the backdrop the app paints itself — a webview can blur only
 * its own pixels, so the compositor is not the only thing that can supply
 * something behind the chrome. Fire and forget: `data-glass` is already set,
 * and the blur level must not wait for the IPC.
 */
export function applyWindowVibrancy(level: GlassEffect, dark: boolean) {
  const root = document.documentElement;
  const settle = (kind: string | null) => {
    if (kind) {
      root.setAttribute("data-vibrancy", kind);
      root.removeAttribute("data-glass-fallback");
    } else {
      root.removeAttribute("data-vibrancy");
      // `[data-glass="off"]` gates the fallback out on the CSS side: with no
      // blur there is no glass to sit on a backdrop.
      root.setAttribute("data-glass-fallback", "");
    }
  };
  setWindowVibrancy(level, dark)
    .then((kind) => settle(kind))
    .catch(() => settle(null));
}

/**
 * Paint the frosted-glass level on `<html>`.
 *
 * `data-glass` selects the `--glass-*` token block in `src/App.css`. The level
 * is independent of the light / dark and palette dimensions (and of the OS
 * scheme), so it is applied on its own rather than through `applyTheme`.
 *
 * A config without a value gets `off` — the opaque "faux glass" band with no
 * `backdrop-filter` and no native backdrop. The backend stamps `standard` into
 * a config that predates that default (`lib.rs`), so only a fresh profile
 * lands here with nothing set.
 */
export function applyGlassEffect(glass: GlassEffect | undefined) {
  const level = glass ?? "off";
  document.documentElement.setAttribute("data-glass", level);
  // The desktop seen *through* the window is blurred by the compositor, not by
  // `backdrop-filter`, so the level also drives a native Mica / Acrylic call.
  applyWindowVibrancy(level, document.documentElement.getAttribute("data-theme") === "dark");
}

// ─── Chat background photo ──────────────────────────────────────────────────

/** Blob URL currently painted as the transcript background. */
let chatBackgroundObjectUrl: string | null = null;
/** Generation counter: a slow read must not overwrite a newer photo. */
let chatBackgroundRequest = 0;

/**
 * Paint the chat transcript photo on `<html>`.
 *
 * The bytes arrive from the backend as a `data:` URL (the config stores only
 * the app-data-relative path) and are turned into a Blob URL: a CSS custom
 * property holding a multi-megabyte data URL would be re-parsed on every style
 * recalculation. `null` clears the photo and restores the plain canvas.
 *
 * Returns the Blob URL now painted, or `null` when there is no photo (or a
 * newer call superseded this one).
 */
export async function applyChatBackground(dataUrl: string | null): Promise<string | null> {
  const request = ++chatBackgroundRequest;
  const root = document.documentElement;

  if (!dataUrl) {
    if (chatBackgroundObjectUrl) {
      URL.revokeObjectURL(chatBackgroundObjectUrl);
      chatBackgroundObjectUrl = null;
    }
    root.removeAttribute("data-chat-bg");
    root.style.removeProperty("--chat-bg-photo");
    return null;
  }

  const blob = await (await fetch(dataUrl)).blob();
  if (request !== chatBackgroundRequest) return chatBackgroundObjectUrl;

  const url = URL.createObjectURL(blob);
  if (chatBackgroundObjectUrl) URL.revokeObjectURL(chatBackgroundObjectUrl);
  chatBackgroundObjectUrl = url;
  root.setAttribute("data-chat-bg", "");
  root.style.setProperty("--chat-bg-photo", `url("${url}")`);
  return url;
}
