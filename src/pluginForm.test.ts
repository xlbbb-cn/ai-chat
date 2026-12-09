import { describe, expect, it } from "vitest";
import {
  colorInputValue,
  dirtyKeys,
  draftIssues,
  fieldIssue,
  firstIssueKey,
  keyValueObject,
  listOf,
  pairsOf,
  prettyJson,
  reveals,
  valuesFromForm,
} from "./pluginForm";
import type { PluginConfigField, PluginConfigView } from "./types";

function field(over: Partial<PluginConfigField>): PluginConfigField {
  return {
    key: "f",
    type: "text",
    title: "F",
    description: "",
    placeholder: "",
    unit: "",
    value: null,
    has_value: false,
    required: false,
    min: null,
    max: null,
    step: null,
    max_length: null,
    options: [],
    advanced: false,
    reveal_when: null,
    default: null,
    presentation: "",
    span: 1,
    max_items: null,
    ...over,
  };
}

function view(fields: PluginConfigField[]): PluginConfigView {
  return {
    plugin_id: "echo",
    mode: "schema",
    page: null,
    form: {
      title: "Echo",
      description: "",
      sections: [
        { key: "main", title: "Main", description: "", note: "", columns: 1, collapsed: false, fields },
      ],
    },
    errors: [],
    schema_error: null,
  };
}

describe("the draft a page loads with", () => {
  it("holds the shape each editor needs, not the shape it was stored in", () => {
    const draft = valuesFromForm(
      view([
        field({ key: "tags", type: "list", value: "one, two\nthree" }),
        field({ key: "headers", type: "keyvalue", value: { Zebra: "z", Accept: "a" } }),
        field({ key: "port", type: "integer", value: "8080" }),
        field({ key: "loud", type: "boolean", value: "true" }),
        field({ key: "token", type: "secret", value: "leaked", has_value: true }),
        field({ key: "mode", type: "enum", value: null }),
      ])
    );
    expect(draft).toEqual({
      tags: ["one", "two", "three"],
      // Object keys arrive sorted, which is how they come back after a save.
      headers: { Accept: "a", Zebra: "z" },
      port: 8080,
      loud: true,
      token: null,
      mode: null,
    });
  });

  it("compares a normalized draft against itself: nothing is dirty on load", () => {
    const page = view([
      field({ key: "tags", type: "list", value: null }),
      field({ key: "limits", type: "keyvalue", value: null }),
      field({ key: "greeting", type: "text", value: "hi", default: "hi" }),
    ]);
    const draft = valuesFromForm(page);
    expect(dirtyKeys(page.form, draft, valuesFromForm(page))).toEqual([]);
  });

  it("names what the user actually changed", () => {
    const page = view([
      field({ key: "greeting", type: "text", value: "hi" }),
      field({ key: "tags", type: "list", value: ["a"] }),
      field({ key: "token", type: "secret" }),
    ]);
    const initial = valuesFromForm(page);
    const draft = { ...initial, greeting: "hello", tags: ["a", "b"], token: "new" };
    expect(dirtyKeys(page.form, draft, initial)).toEqual(["greeting", "tags", "token"]);
  });
});

describe("field issues mirror the Rust validator", () => {
  it("says nothing about a null value unless the schema requires one", () => {
    expect(fieldIssue(field({ key: "a" }), null)).toBeNull();
    expect(fieldIssue(field({ key: "a", required: true }), null)).toEqual({
      code: "required",
    });
    // A secret is never demanded: an unset one keeps what the folder holds.
    expect(fieldIssue(field({ key: "a", type: "secret", required: true }), null)).toBeNull();
    expect(fieldIssue(field({ key: "a", type: "secret", required: true }), "")).toBeNull();
  });

  it("refuses an emptied text box, because nothing would be stored", () => {
    expect(fieldIssue(field({ key: "a" }), "   ")).toEqual({ code: "required" });
    expect(fieldIssue(field({ key: "a" }), "ok")).toBeNull();
  });

  it("counts characters, not UTF-16 units", () => {
    // One emoji is two JS units but one code point, like `chars().count()`.
    expect(fieldIssue(field({ key: "a", max_length: 1 }), "🐇")).toBeNull();
    expect(fieldIssue(field({ key: "a", max_length: 1 }), "🐇🐇")).toEqual({
      code: "maxLength",
      limit: 1,
    });
  });

  it("holds a number to its bounds and a whole number to its kind", () => {
    const bounded = field({ key: "n", type: "number", min: 0, max: 5000 });
    expect(fieldIssue(bounded, 0)).toBeNull();
    expect(fieldIssue(bounded, -1)).toEqual({ code: "min", min: 0 });
    expect(fieldIssue(bounded, 5001)).toEqual({ code: "max", max: 5000 });
    expect(fieldIssue(bounded, "abc")).toEqual({ code: "number" });
    expect(fieldIssue(field({ key: "n", type: "integer" }), 1.5)).toEqual({
      code: "integer",
    });
  });

  it("keeps an enum and a multiselect inside their options", () => {
    const options = [
      { value: "text", label: "Text" },
      { value: "json", label: "JSON" },
    ];
    expect(fieldIssue(field({ key: "m", type: "enum", options }), "text")).toBeNull();
    expect(fieldIssue(field({ key: "m", type: "enum", options }), "xml")).toEqual({
      code: "option",
    });
    expect(
      fieldIssue(field({ key: "m", type: "multiselect", options }), ["text", "json"])
    ).toBeNull();
    expect(
      fieldIssue(field({ key: "m", type: "multiselect", options }), ["text", "xml"])
    ).toEqual({ code: "option" });
  });

  it("refuses the same key/value name twice but allows an empty row", () => {
    const pairField = field({ key: "h", type: "keyvalue" });
    expect(fieldIssue(pairField, keyValueObject(pairsOf([{ key: " ", value: "x" }])))).toBeNull();
    expect(
      fieldIssue(pairField, [ { key: "A", value: "1" }, { key: "A", value: "2" } ])
    ).toEqual({ code: "duplicateKey" });
  });

  it("caps lists", () => {
    expect(
      fieldIssue(field({ key: "t", type: "list", max_items: 2 }), ["a", "b", "c"])
    ).toEqual({ code: "maxItems", limit: 2 });
  });

  it("parses JSON and accepts the empty box", () => {
    expect(fieldIssue(field({ key: "j", type: "json" }), "")).toBeNull();
    expect(fieldIssue(field({ key: "j", type: "json" }), '{"a":1}')).toBeNull();
    expect(fieldIssue(field({ key: "j", type: "json" }), "{oops")).toEqual({
      code: "json",
    });
  });

  it("wants a scheme on a URL and six hex digits on a colour", () => {
    const url = field({ key: "u", type: "url" });
    expect(fieldIssue(url, "https://example.com/x")).toBeNull();
    expect(fieldIssue(url, "example.com")).toEqual({ code: "url" });
    const color = field({ key: "c", type: "color" });
    expect(fieldIssue(color, "#1f6feb")).toBeNull();
    expect(fieldIssue(color, "abc")).toBeNull();
    expect(fieldIssue(color, "#12345")).toEqual({ code: "color" });
  });
});

describe("a hidden field is still validated", () => {
  const gate = field({
    key: "url",
    type: "url",
    required: true,
    reveal_when: { key: "mode", equals: "webhook" },
  });
  const mode = field({ key: "mode", type: "enum", value: "text" });

  it("keeps the field out of the visible order", () => {
    const page = view([mode, gate]);
    const draft = valuesFromForm(page);
    const issues = draftIssues(page.form, draft);
    expect(issues.has("url")).toBe(true);
    // …and the scroll target is null, because no input is on screen.
    expect(firstIssueKey(page.form, draft, issues)).toBeNull();
  });

  it("reports the field once the gate opens it", () => {
    const page = view([mode, gate]);
    const closed = valuesFromForm(page);
    expect(reveals(gate, closed)).toBe(false);
    const open = { ...closed, mode: "webhook", url: "https://example.com" };
    expect(reveals(gate, open)).toBe(true);
    expect(draftIssues(page.form, open).size).toBe(0);
  });
});

describe("small helpers the controls lean on", () => {
  it("formats valid JSON and refuses invalid JSON", () => {
    expect(prettyJson('{"a":1}')).toBe('{\n  "a": 1\n}');
    expect(prettyJson("{oops")).toBeNull();
    expect(prettyJson("")).toBeNull();
  });

  it("expands a short colour for the swatch input", () => {
    expect(colorInputValue("#ABC")).toBe("#aabbcc");
    expect(colorInputValue("1f6feb")).toBe("#1f6feb");
    expect(colorInputValue("nonsense")).toBe("#000000");
  });

  it("splits a typed line into items and drops blanks", () => {
    expect(listOf(" a, b\n, c ")).toEqual(["a", "b", "c"]);
    expect(listOf(null)).toEqual([]);
  });

  it("round-trips pairs through the stored object", () => {
    const pairs = pairsOf({ Accept: "application/json" });
    expect(pairs).toEqual([{ key: "Accept", value: "application/json" }]);
    expect(keyValueObject(pairs)).toEqual({ Accept: "application/json" });
  });
});
