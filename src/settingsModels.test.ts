/**
 * Regression tests for the pure config helpers that moved out of
 * `SettingsPanel.tsx` into `utils/settingsModels.ts`. The expectations describe
 * the behaviour the panel relied on before the move; they are derived from the
 * documented contract of each function, not from the current output.
 *
 * `openExternalUrl` pulls in the Tauri opener plugin, which has no node
 * implementation — the module is mocked so the file can be loaded at all.
 */
import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

import {
  mergeModels,
  normalizeConversationHeader,
  normalizeCustomHeaders,
  parseLimitInput,
  updateModelSettings,
  withSelfEvolutionTools,
} from "./utils/settingsModels";

describe("mergeModels", () => {
  it("unions current and incoming, trimming and dropping blanks", () => {
    expect(mergeModels(["a", " b "], ["b", "", "c"])).toEqual(["a", "b", "c"]);
  });
  it("treats an undefined current list as empty", () => {
    expect(mergeModels(undefined, ["x"])).toEqual(["x"]);
  });
  it("keeps first-seen order and removes duplicates", () => {
    expect(mergeModels(["m1", "m2"], ["m1", "m3", "m2"])).toEqual(["m1", "m2", "m3"]);
  });
});

describe("withSelfEvolutionTools", () => {
  it("adds both required tools when the mode is on", () => {
    expect(withSelfEvolutionTools(["shell"], true)).toEqual(["shell", "file_actions", "memory"]);
  });
  it("does not duplicate a required tool that is already selected", () => {
    expect(withSelfEvolutionTools(["memory"], true)).toEqual(["memory", "file_actions"]);
  });
  it("leaves the selection untouched when the mode is off", () => {
    expect(withSelfEvolutionTools(["memory"], false)).toEqual(["memory"]);
    expect(withSelfEvolutionTools(undefined, false)).toEqual([]);
  });
});

describe("updateModelSettings", () => {
  it("merges a patch over the existing settings without mutating them", () => {
    const settings = { temperature: 0.5 };
    const next = updateModelSettings(settings, { top_p: 0.9 });
    expect(next).toEqual({ temperature: 0.5, top_p: 0.9 });
    expect(settings).toEqual({ temperature: 0.5 });
  });
  it("starts from an empty object when there are no settings yet", () => {
    expect(updateModelSettings(undefined, { temperature: 1 })).toEqual({ temperature: 1 });
  });
});

describe("normalizeCustomHeaders", () => {
  it("trims names and drops rows whose name is blank", () => {
    expect(
      normalizeCustomHeaders([
        { name: "  X-Trace  ", value: "1" },
        { name: "   ", value: "2" },
      ])
    ).toEqual([{ name: "X-Trace", value: "1" }]);
  });
  it("returns an empty list for undefined input", () => {
    expect(normalizeCustomHeaders(undefined)).toEqual([]);
  });
});

describe("normalizeConversationHeader", () => {
  it("returns the trimmed name", () => {
    expect(normalizeConversationHeader("  X-Conversation  ")).toBe("X-Conversation");
  });
  it("maps a blank name to undefined (use the default)", () => {
    expect(normalizeConversationHeader("   ")).toBeUndefined();
    expect(normalizeConversationHeader(undefined)).toBeUndefined();
  });
});

describe("parseLimitInput", () => {
  it("parses a non-negative whole number, flooring fractions", () => {
    expect(parseLimitInput("7")).toBe(7);
    expect(parseLimitInput("2.9")).toBe(2);
  });
  it("lets 0 through (it means no limit)", () => {
    expect(parseLimitInput("0")).toBe(0);
  });
  it("maps empty, negative, and unparsable input to undefined", () => {
    expect(parseLimitInput("")).toBeUndefined();
    expect(parseLimitInput("  ")).toBeUndefined();
    expect(parseLimitInput("-1")).toBeUndefined();
    expect(parseLimitInput("abc")).toBeUndefined();
  });
});
