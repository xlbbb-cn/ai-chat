/**
 * The pure half of a plugin settings page: draft values in, draft values out,
 * plus the window's copy of the rules `plugins::config::validate` enforces.
 *
 * Nothing here touches the DOM or i18n, so `npm test` holds it to the Rust
 * behaviour without a browser: a field is valid on both sides or on neither,
 * and what the form *says* is chosen later from the issue code this returns.
 */
import type {
  PluginConfigField,
  PluginConfigForm,
  PluginConfigView,
} from "./types";

/** What the form holds while the user edits: field key → raw value. */
export type PluginDraft = Record<string, unknown>;

/** One row of the `keyvalue` editor; the draft keeps the schema's own object. */
export interface KeyValuePair {
  key: string;
  value: string;
}

/** Why a field is not saveable, in the form's own vocabulary (never a sentence). */
export type IssueCode =
  | "required"
  | "number"
  | "integer"
  | "min"
  | "max"
  | "maxLength"
  | "maxItems"
  | "option"
  | "json"
  | "url"
  | "color"
  | "duplicateKey";

export interface FieldIssue {
  code: IssueCode;
  /** `maxLength` / `maxItems` bound. */
  limit?: number;
  /** `min` / `max` bound. */
  min?: number;
  max?: number;
}

/** Every declared field, in schema order. */
export function fieldsOf(form: PluginConfigForm | null): PluginConfigField[] {
  return form ? form.sections.flatMap((section) => section.fields) : [];
}

function textOf(value: unknown): string {
  if (typeof value === "string") return value;
  if (value == null) return "";
  return String(value);
}

/** Text items, whether the value is the editor's array or a typed line. */
export function listOf(value: unknown): string[] {
  if (Array.isArray(value)) {
    return value.map((item) => textOf(item)).filter((item) => item.length > 0);
  }
  if (typeof value === "string") {
    return value
      .split(/[,\n]/)
      .map((part) => part.trim())
      .filter((part) => part.length > 0);
  }
  return [];
}

/**
 * Rows of the `keyvalue` editor. Object keys are sorted, which is also how
 * `serde_json` stores them — so saving does not reorder the rows under the
 * cursor on the next load.
 */
export function pairsOf(value: unknown): KeyValuePair[] {
  if (Array.isArray(value)) {
    return value.map((item) => {
      const entry = (item ?? {}) as Record<string, unknown>;
      return { key: textOf(entry.key), value: textOf(entry.value) };
    });
  }
  if (value && typeof value === "object") {
    return Object.entries(value as Record<string, unknown>)
      .map(([key, entry]) => ({ key, value: textOf(entry) }))
      .sort((a, b) => a.key.localeCompare(b.key));
  }
  if (typeof value === "string") {
    return value
      .split("\n")
      .map((line) => line.trim())
      .filter((line) => line.length > 0)
      .map((line) => {
        const at = line.indexOf("=");
        return at < 0
          ? { key: line, value: "" }
          : { key: line.slice(0, at).trim(), value: line.slice(at + 1).trim() };
      });
  }
  return [];
}

/** Rows back to the stored shape: blank names are what an empty row means. */
export function keyValueObject(pairs: KeyValuePair[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (const pair of pairs) {
    const key = pair.key.trim();
    if (key) out[key] = pair.value;
  }
  return out;
}

/** The textarea's text for a `json` field, whatever shape it was stored in. */
export function jsonText(value: unknown): string {
  if (typeof value === "string") return value;
  if (value == null) return "";
  return JSON.stringify(value, null, 2);
}

/** Pretty-printed JSON, or `null` when there is nothing valid to format. */
export function prettyJson(value: unknown): string | null {
  const text = jsonText(value);
  if (text.trim() === "") return null;
  try {
    return JSON.stringify(JSON.parse(text), null, 2);
  } catch {
    return null;
  }
}

/** `input[type=color]` only speaks `#rrggbb`; anything else falls back to black. */
export function colorInputValue(value: unknown): string {
  const hex = textOf(value).trim().replace(/^#/, "").toLowerCase();
  if (/^[0-9a-f]{6}$/.test(hex)) return `#${hex}`;
  if (/^[0-9a-f]{3}$/.test(hex)) {
    return `#${hex
      .split("")
      .map((digit) => digit + digit)
      .join("")}`;
  }
  return "#000000";
}

/**
 * One stored value, normalized into what an editor can hold: arrays for lists,
 * an object for pairs, text for JSON, a number for numbers.
 *
 * A page always loads through here, so the draft and the initial copy it is
 * compared against are the same shape.
 */
export function draftValue(field: PluginConfigField): unknown {
  switch (field.type) {
    case "secret":
      // Never echoed: `null` means "keep what is stored".
      return null;
    case "boolean":
      return field.value === true || field.value === "true" || field.value === 1;
    case "number":
    case "integer": {
      if (field.value == null || field.value === "") return null;
      const number =
        typeof field.value === "number" ? field.value : Number(field.value);
      return Number.isFinite(number) ? number : null;
    }
    case "list":
    case "multiselect":
      return listOf(field.value);
    case "keyvalue":
      return keyValueObject(pairsOf(field.value));
    case "json":
      return jsonText(field.value);
    default:
      return field.value ?? null;
  }
}

/** Draft values for one settings page; secrets start empty (kept unless typed). */
export function valuesFromForm(view: PluginConfigView | null): PluginDraft {
  const out: PluginDraft = {};
  for (const field of fieldsOf(view?.form ?? null)) {
    out[field.key] = draftValue(field);
  }
  return out;
}

/** `true` when the schema gave the field a default a reset could install. */
export function hasDefault(field: PluginConfigField): boolean {
  return field.type !== "secret" && field.default != null;
}

/**
 * What "reset" installs, for the fields that declare a default.
 *
 * Run through `draftValue` like a load, so a JSON default (`{ a: 1 }`) and the
 * text the textarea holds compare equal and the reset button disappears once it
 * has been pressed.
 */
export function defaultsFromForm(view: PluginConfigView | null): PluginDraft {
  const out: PluginDraft = {};
  for (const field of fieldsOf(view?.form ?? null)) {
    if (!hasDefault(field)) continue;
    out[field.key] = draftValue({ ...field, value: field.default });
  }
  return out;
}

/**
 * The `reveal_when` gate. Layout only: the backend validates every declared
 * field, so a hidden one that is invalid still fails the save — the window
 * lists those under the form rather than beside an input nobody can see.
 */
export function reveals(
  field: PluginConfigField,
  draft: PluginDraft
): boolean {
  const rule = field.reveal_when;
  if (!rule) return true;
  return (
    JSON.stringify(draft[rule.key] ?? null) ===
    JSON.stringify(rule.equals ?? null)
  );
}

/** Structural equality over draft values (arrays and objects included). */
export function sameValue(left: unknown, right: unknown): boolean {
  const a = left === undefined ? null : left;
  const b = right === undefined ? null : right;
  if (a === null || b === null) return a === b;
  if (typeof a !== "object" && typeof b !== "object") return a === b;
  return JSON.stringify(a) === JSON.stringify(b);
}

/** Keys whose draft differs from what the backend served. */
export function dirtyKeys(
  form: PluginConfigForm | null,
  draft: PluginDraft,
  initial: PluginDraft
): string[] {
  return fieldsOf(form)
    .filter((field) => !sameValue(draft[field.key], initial[field.key]))
    .map((field) => field.key);
}

function tooLong(field: PluginConfigField, text: string): FieldIssue | null {
  if (field.max_length == null) return null;
  // Code points, like `chars().count()` on the other side: an emoji is one.
  return [...text].length > field.max_length
    ? { code: "maxLength", limit: field.max_length }
    : null;
}

function tooMany(field: PluginConfigField, count: number): FieldIssue | null {
  if (field.max_items == null) return null;
  return count > field.max_items
    ? { code: "maxItems", limit: field.max_items }
    : null;
}

/**
 * The first thing wrong with one field, mirroring `coerce` branch for branch.
 *
 * `null` is "nothing to store", not "invalid": the backend skips it unless the
 * schema says `required`, and a `secret` is never demanded because an unset one
 * simply keeps whatever the plugin folder already holds.
 */
export function fieldIssue(
  field: PluginConfigField,
  value: unknown
): FieldIssue | null {
  if (field.type === "secret") {
    if (value == null || value === "") return null;
    return typeof value === "string" ? tooLong(field, value) : null;
  }
  if (value == null) return field.required ? { code: "required" } : null;

  switch (field.type) {
    case "boolean":
      return null;
    case "number":
    case "integer": {
      const number = typeof value === "number" ? value : Number(textOf(value));
      if (!Number.isFinite(number)) return { code: "number" };
      if (field.type === "integer" && !Number.isInteger(number)) {
        return { code: "integer" };
      }
      if (field.min != null && number < field.min) {
        return { code: "min", min: field.min };
      }
      if (field.max != null && number > field.max) {
        return { code: "max", max: field.max };
      }
      return null;
    }
    case "enum": {
      const text = textOf(value);
      if (text.trim() === "") return { code: "required" };
      if (
        field.options.length > 0 &&
        !field.options.some((option) => option.value === text)
      ) {
        return { code: "option" };
      }
      return null;
    }
    case "multiselect": {
      const items = listOf(value);
      if (
        field.options.length > 0 &&
        items.some(
          (item) => !field.options.some((option) => option.value === item)
        )
      ) {
        return { code: "option" };
      }
      return tooMany(field, items.length);
    }
    case "list":
      return tooMany(field, listOf(value).length);
    case "keyvalue": {
      const pairs = pairsOf(value);
      const names = pairs
        .map((pair) => pair.key.trim())
        .filter((name) => name.length > 0);
      if (new Set(names).size !== names.length) return { code: "duplicateKey" };
      return tooMany(field, names.length);
    }
    case "json": {
      const text = jsonText(value);
      if (text.trim() === "") return null;
      try {
        JSON.parse(text);
        return null;
      } catch {
        return { code: "json" };
      }
    }
    case "url": {
      const text = textOf(value).trim();
      if (text === "") return { code: "required" };
      if (!/^https?:\/\//i.test(text)) return { code: "url" };
      return tooLong(field, text);
    }
    case "color": {
      const text = textOf(value).trim();
      if (text === "") return { code: "required" };
      return /^#?([0-9a-f]{3}|[0-9a-f]{6})$/i.test(text)
        ? null
        : { code: "color" };
    }
    default: {
      // text / multiline / code / path: an empty box is not a value.
      const text = textOf(value);
      if (text.trim() === "") return { code: "required" };
      return tooLong(field, text);
    }
  }
}

/**
 * Every field that would be refused, keyed by field. Includes fields hidden by
 * `reveal_when`, because the backend validates them too.
 */
export function draftIssues(
  form: PluginConfigForm | null,
  draft: PluginDraft
): Map<string, FieldIssue> {
  const out = new Map<string, FieldIssue>();
  for (const field of fieldsOf(form)) {
    const issue = fieldIssue(field, draft[field.key]);
    if (issue) out.set(field.key, issue);
  }
  return out;
}

/** The first *visible* field with an issue: where a failed save scrolls to. */
export function firstIssueKey(
  form: PluginConfigForm | null,
  draft: PluginDraft,
  issues: Map<string, FieldIssue>
): string | null {
  for (const field of fieldsOf(form)) {
    if (issues.has(field.key) && reveals(field, draft)) return field.key;
  }
  return null;
}
