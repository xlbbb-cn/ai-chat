/**
 * The UI font pair, for the two surfaces that cannot read `src/App.css`.
 *
 * The stylesheet owns the contract: `--font-sans` and `--font-mono` are declared
 * once in `:root` (Inter for Latin, MiSans for Chinese, the system CJK stack
 * last) and every rule asks for the token. Two places cannot do that — a print
 * document is built as its own HTML with none of the app's CSS, and a diagram
 * theme keeps plain strings — so they ask here instead of writing a family list
 * of their own.
 *
 * Always read the token at call time; the fallbacks below only cover a context
 * where no stylesheet is loaded, and exist so a document never renders in the
 * browser default. Keep them in step with `src/App.css`.
 */

/** Mirrors `--font-sans`; used only when the token is unreadable. */
export const UI_FONT_FALLBACK =
  '"Inter", "MiSans", -apple-system, BlinkMacSystemFont, "Segoe UI", Arial, "Microsoft YaHei", "PingFang SC", "Noto Sans CJK SC", sans-serif';

/** Mirrors `--font-mono`; used only when the token is unreadable. */
export const CODE_FONT_FALLBACK =
  '"Cascadia Code", Consolas, ui-monospace, "SF Mono", Menlo, "MiSans", "Microsoft YaHei", monospace';

/** Read a font token off the document root, falling back to the literal. */
export function readFontToken(name: "--font-sans" | "--font-mono", fallback: string): string {
  if (typeof document === "undefined") return fallback;
  const value = window.getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return value || fallback;
}
