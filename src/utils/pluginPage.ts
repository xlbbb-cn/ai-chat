/**
 * The message contract between a plugin's own settings page (`config_page`) and
 * the modal that hosts it (`components/PluginPageModal.tsx`).
 *
 * The page is served by the `pluginpage` scheme from the plugin's own folder
 * and rendered in an `<iframe sandbox="allow-scripts">` — an opaque origin, so
 * the frame cannot touch the app's DOM, its storage or the Tauri IPC surface
 * (the same property `utils/htmlFigure.ts` documents). Everything the page
 * learns or asks for therefore crosses this one channel, as a tagged message:
 *
 * - frame → parent `ready` — the page is mounted; the parent answers `values`.
 * - frame → parent `save {values}` — the parent validates and persists through
 *   `save_plugin_config` (the command every other settings surface uses) and
 *   answers `saved {ok}` or `saved {ok: false, errors}`.
 * - frame → parent `call {id, tool, args}` — run one of the plugin's own tools
 *   (`call_plugin_page_tool`); the parent answers `result {id, ok, value}` or
 *   `result {id, ok: false, error}`, one call at a time. This is how a page
 *   acts — probe a connection, start a login — without needing a network.
 * - frame → parent `close` — the parent closes the modal.
 * - parent → frame `values {values, secrets, theme, tokens}` — sent on `ready`
 *   and again when the app's theme or palette changes, so a page can follow it
 *   without a reload.
 *
 * The parent checks `event.source` (the frame's own window) before it looks at
 * the payload, so app code is never driven by a message another frame posted.
 */

/** Message tag both sides of the frame boundary agree on. */
export const PLUGIN_PAGE_TAG = "plugin-page";

/** One validation failure; an empty `key` means the page, not a field. */
export interface PluginPageError {
  key: string;
  message: string;
}

/** What the page asks the host for. */
export type PluginPageRequest =
  | { type: "ready" }
  | { type: "save"; values: Record<string, unknown> }
  | { type: "call"; id: string; tool: string; args?: Record<string, unknown> }
  | { type: "close" };

/** What the host answers with (or pushes on a theme change). */
export type PluginPageReply =
  | {
      type: "values";
      values: Record<string, unknown>;
      secrets: string[];
      /** Loopback services the page may reach (`page_connect`). */
      connect: string[];
      theme: "light" | "dark";
      tokens: Record<string, string>;
    }
  | { type: "result"; id: string; ok: true; value: unknown }
  | { type: "result"; id: string; ok: false; error: string }
  | { type: "theme"; theme: "light" | "dark"; tokens: Record<string, string> }
  | { type: "saved"; ok: true }
  | { type: "saved"; ok: false; errors: PluginPageError[] };

/** One tagged message, ready for `postMessage`. */
export function pluginPageMessage(
  message: PluginPageRequest | PluginPageReply,
): Record<string, unknown> {
  return { tag: PLUGIN_PAGE_TAG, ...message };
}

/**
 * Read one incoming message, or `null` for anything that is not a well-formed
 * request from our tag.
 *
 * A `save` without an object payload is refused here rather than persisted:
 * `save_plugin_config` expects an object, and a page that sends something else
 * has the contract wrong.
 */
export function parsePluginPageRequest(data: unknown): PluginPageRequest | null {
  if (!data || typeof data !== "object") return null;
  const message = data as {
    tag?: unknown;
    type?: unknown;
    values?: unknown;
    id?: unknown;
    tool?: unknown;
    args?: unknown;
  };
  if (message.tag !== PLUGIN_PAGE_TAG) return null;
  switch (message.type) {
    case "ready":
      return { type: "ready" };
    case "close":
      return { type: "close" };
    case "save": {
      const values = message.values;
      if (!values || typeof values !== "object" || Array.isArray(values)) return null;
      return { type: "save", values: values as Record<string, unknown> };
    }
    case "call": {
      if (typeof message.tool !== "string" || !message.tool) return null;
      const args = message.args;
      if (
        args !== undefined &&
        (typeof args !== "object" || args === null || Array.isArray(args))
      ) {
        return null;
      }
      // An id the page forgot is tolerated (the reply carries an empty one); a
      // tool it forgot is not, since there would be nothing to run.
      const id =
        typeof message.id === "string" || typeof message.id === "number"
          ? String(message.id)
          : "";
      return {
        type: "call",
        id,
        tool: message.tool,
        args: args as Record<string, unknown> | undefined,
      };
    }
    default:
      return null;
  }
}

/**
 * Coerce a failed `save_plugin_config` rejection into the error list the page
 * understands.
 *
 * The command rejects with `[{key, message}]` (per-field) or with a plain
 * string (a whole-command failure); both arrive here, and the page should see
 * one shape either way.
 */
export function pluginPageErrors(raw: unknown): PluginPageError[] {
  if (Array.isArray(raw)) {
    const out: PluginPageError[] = [];
    for (const item of raw) {
      if (!item || typeof item !== "object") continue;
      const entry = item as { key?: unknown; message?: unknown };
      out.push({
        key: typeof entry.key === "string" ? entry.key : "",
        message:
          typeof entry.message === "string" ? entry.message : String(entry.message ?? ""),
      });
    }
    if (out.length > 0) return out;
  }
  return [{ key: "", message: typeof raw === "string" ? raw : String(raw) }];
}

/** The current app theme, as the modal reports it to the page. */
export function currentTheme(): "light" | "dark" {
  return document.documentElement.dataset.theme === "dark" ? "dark" : "light";
}
