import type { AppConfig } from "./types";

/**
 * Config fields that belong to a *different* surface than the Settings form,
 * and are written by that surface the moment they change.
 *
 * Every save from Settings is a read-modify-write of the whole config document
 * (`saveConfig` takes the entire `AppConfig`), so a form opened ten minutes ago
 * is holding a stale copy of these. Writing that copy back is how a user loses
 * a setting they changed elsewhere — the reason each call site re-read the
 * document before saving.
 *
 * They used to re-read it inline, five copies of the same three lines, and the
 * copies had already drifted: `applyPromptEditor` (system message) preserved
 * `workspace_dir` and `chat_background` but not `selected_tools`, so editing
 * the prompt after ticking a tool in the tools panel put the old selection
 * back. One list, one merge, so a new owner is added once.
 *
 * The better fix is a patch-shaped backend (`set_config_patch`) that sends only
 * what changed and cannot roll anything back; that needs a Rust-side change and
 * waits for its own step. This one stops the bleeding.
 */
export const CONFIG_FIELDS_OWNED_ELSEWHERE = [
  /** Titlebar workspace switcher. */
  "workspace_dir",
  /** Settings' own background-photo row, which persists on pick. */
  "chat_background",
  /** The tools panel's switch rows, which persist on toggle. */
  "selected_tools",
  "plugins_enabled",
] as const;

export type ConfigFieldOwnedElsewhere = (typeof CONFIG_FIELDS_OWNED_ELSEWHERE)[number];

/**
 * Build the document to save from this form's copy plus the fields another
 * surface may have changed since it was opened.
 *
 * `overrides` exists for the one case that re-reads a field and then applies a
 * rule of its own to it: the Save Changes path keeps `selected_tools` from disk
 * but re-applies the tools `self_evolution_mode` forces on, so the forced pair
 * survives a toggle-off-then-save.
 */
export function mergeConfigSave(
  mine: AppConfig,
  persisted: AppConfig,
  overrides: Partial<Pick<AppConfig, ConfigFieldOwnedElsewhere>> = {}
): AppConfig {
  return {
    ...mine,
    workspace_dir: persisted.workspace_dir,
    // `null` rather than `undefined`: "no photo" is a value the backend stores.
    chat_background: persisted.chat_background ?? null,
    selected_tools: persisted.selected_tools ?? [],
    // `false` rather than `undefined`: the switch lives in the tools panel now,
    // and the backend's own default is off (`lib.rs`).
    plugins_enabled: persisted.plugins_enabled ?? false,
    ...overrides,
  };
}

/**
 * The other side of the same hazard: a surface that owns *few* fields writing
 * them onto the document as it is now.
 *
 * `mergeConfigSave` protects a form that owns most fields against the couple it
 * does not. A panel that owns only one or two needs the opposite shape — read
 * the document fresh, then set its own fields on it. The tools panel spread a
 * copy it had loaded once on mount, so ticking a tool after editing the system
 * prompt in Settings wrote the old prompt back.
 *
 * Rule of thumb: if the caller owns most of the document use `mergeConfigSave`,
 * if it owns one or two fields use this. Both re-read; neither writes a copy it
 * read at an earlier time.
 */
export function patchConfigSave(
  owned: Partial<AppConfig>,
  persisted: AppConfig
): AppConfig {
  return { ...persisted, ...owned };
}
