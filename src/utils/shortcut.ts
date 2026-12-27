/**
 * Keyboard shortcuts for the voice capsule (the configurable microphone
 * toggle). Pure: parsing / canonical formatting / matching of a stored chord
 * such as `Ctrl+Shift+M`.
 *
 * Rules:
 * - At least one of Ctrl / Alt / Meta is required — Shift alone would steal
 *   ordinary shifted typing.
 * - The key is A–Z, 0–9, F1–F12 or one of the small named keys below.
 * - Matching requires an exactly equal modifier set, so `Ctrl+M` is never
 *   triggered by `Ctrl+Shift+M`.
 * - Letters and digits resolve from `KeyboardEvent.code` when present (the
 *   physical key), so a recorded shortcut keeps working on layouts whose
 *   letters move around.
 */

export interface ShortcutChord {
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  meta: boolean;
  key: string;
}

/** The subset of `KeyboardEvent` this module reads; tests pass plain objects. */
export interface ShortcutKeyEvent {
  key: string;
  code?: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
}

/** Default capsule microphone toggle; mirrors `config.rs`'s default. */
export const DEFAULT_MIC_SHORTCUT = "Ctrl+M";

const NAMED_KEYS: Record<string, string> = {
  space: "Space",
  enter: "Enter",
  tab: "Tab",
  backspace: "Backspace",
  delete: "Delete",
  insert: "Insert",
  home: "Home",
  end: "End",
  pageup: "PageUp",
  pagedown: "PageDown",
  arrowup: "ArrowUp",
  arrowdown: "ArrowDown",
  arrowleft: "ArrowLeft",
  arrowright: "ArrowRight",
};

const CODE_NAMED: Record<string, string> = {
  Space: "Space",
  Enter: "Enter",
  NumpadEnter: "Enter",
  Tab: "Tab",
  Backspace: "Backspace",
  Delete: "Delete",
  Insert: "Insert",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
  ArrowUp: "ArrowUp",
  ArrowDown: "ArrowDown",
  ArrowLeft: "ArrowLeft",
  ArrowRight: "ArrowRight",
};

const MODIFIER_KEY_NAMES = new Set(["Control", "Alt", "Shift", "Meta", "OS"]);

function normalizeKeyToken(token: string): string | null {
  const lower = token.trim().toLowerCase();
  if (!lower) return null;
  if (NAMED_KEYS[lower]) return NAMED_KEYS[lower];
  if (/^[a-z0-9]$/.test(lower)) return lower.toUpperCase();
  const fn = /^f([1-9]|1[0-2])$/.exec(lower);
  if (fn) return `F${fn[1]}`;
  return null;
}

/** Parse a stored shortcut string; `null` means "disabled / invalid". */
export function parseShortcut(text: string | null | undefined): ShortcutChord | null {
  const raw = (text ?? "").trim();
  if (!raw) return null;
  const parts = raw.split("+").map((part) => part.trim());
  if (parts.length < 2) return null;
  let ctrl = false;
  let alt = false;
  let shift = false;
  let meta = false;
  let key: string | null = null;
  for (const part of parts) {
    const lower = part.toLowerCase();
    if (!lower) return null;
    if (lower === "ctrl" || lower === "control" || lower === "⌃") ctrl = true;
    else if (lower === "alt" || lower === "option" || lower === "opt" || lower === "⌥") alt = true;
    else if (lower === "shift" || lower === "⇧") shift = true;
    else if (
      lower === "meta" ||
      lower === "cmd" ||
      lower === "command" ||
      lower === "super" ||
      lower === "win" ||
      lower === "⌘"
    ) {
      meta = true;
    } else {
      if (key !== null) return null;
      key = normalizeKeyToken(part);
      if (key === null) return null;
    }
  }
  if (key === null || !(ctrl || alt || meta)) return null;
  return { ctrl, alt, shift, meta, key };
}

/** Canonical text form: `Ctrl+Alt+Shift+Meta+Key`. */
export function formatShortcut(chord: ShortcutChord): string {
  const parts: string[] = [];
  if (chord.ctrl) parts.push("Ctrl");
  if (chord.alt) parts.push("Alt");
  if (chord.shift) parts.push("Shift");
  if (chord.meta) parts.push("Meta");
  parts.push(chord.key);
  return parts.join("+");
}

/** The canonical key token a keyboard event names, or null for unsupported keys. */
function eventKeyToken(event: ShortcutKeyEvent): string | null {
  const code = event.code ?? "";
  const letter = /^Key([A-Z])$/.exec(code);
  if (letter) return letter[1];
  const digit = /^Digit([0-9])$/.exec(code);
  if (digit) return digit[1];
  if (code && CODE_NAMED[code]) return CODE_NAMED[code];
  if (/^F([1-9]|1[0-2])$/.test(code)) return code;
  const key = event.key ?? "";
  if (key === " ") return "Space";
  if (key.length === 1 && /^[a-zA-Z0-9]$/.test(key)) return key.toUpperCase();
  if (/^F([1-9]|1[0-2])$/.test(key)) return key;
  return NAMED_KEYS[key.toLowerCase()] ?? null;
}

/** Bare modifier presses (while recording, wait for the final key). */
export function isModifierKey(event: Pick<ShortcutKeyEvent, "key">): boolean {
  return MODIFIER_KEY_NAMES.has(event.key);
}

/** Build the chord currently held down, for the Settings recorder. */
export function shortcutFromKeyboardEvent(event: ShortcutKeyEvent): ShortcutChord | null {
  if (isModifierKey(event)) return null;
  const key = eventKeyToken(event);
  if (!key) return null;
  if (!(event.ctrlKey || event.altKey || event.metaKey)) return null;
  return {
    ctrl: event.ctrlKey,
    alt: event.altKey,
    shift: event.shiftKey,
    meta: event.metaKey,
    key,
  };
}

/** Whether a keydown is this chord (modifiers must match exactly). */
export function matchesShortcut(event: ShortcutKeyEvent, chord: ShortcutChord): boolean {
  if (
    event.ctrlKey !== chord.ctrl ||
    event.altKey !== chord.alt ||
    event.shiftKey !== chord.shift ||
    event.metaKey !== chord.meta
  ) {
    return false;
  }
  return eventKeyToken(event) === chord.key;
}
