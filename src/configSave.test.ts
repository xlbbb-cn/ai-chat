import { describe, expect, it } from "vitest";
import {
  CONFIG_FIELDS_OWNED_ELSEWHERE,
  mergeConfigSave,
  patchConfigSave,
} from "./configSave";
import type { AppConfig } from "./types";

function baseConfig(): AppConfig {
  return {
    api_base_url: "https://example.test/v1",
    api_key: "sk-test",
    model: "test-model",
    system_message: "on disk",
  };
}

function mineCopy(): AppConfig {
  return {
    ...baseConfig(),
    model: "picked-in-form",
    system_message: "edited in form",
    workspace_dir: "/stale/from/open",
    chat_background: "/stale/open.png",
    selected_tools: ["stale_tool"],
    plugins_enabled: true,
  };
}

function persistedCopy(): AppConfig {
  return {
    ...baseConfig(),
    model: "changed-elsewhere",
    workspace_dir: "/current/workspace",
    chat_background: "/current/photo.png",
    selected_tools: ["chosen_in_tools_panel"],
    plugins_enabled: false,
  };
}

/** Read a field by name, for the assertions that are driven by the owner list. */
function asRecord(config: AppConfig): Record<string, unknown> {
  return config as unknown as Record<string, unknown>;
}

describe("mergeConfigSave", () => {
  /**
   * Driven by the exported list, so adding an owner without handling it in
   * `mergeConfigSave` fails here instead of rolling a setting back in the app.
   */
  it("takes every field another surface owns from the re-read document", () => {
    const merged = mergeConfigSave(mineCopy(), persistedCopy());
    const mine = asRecord(mineCopy());
    const persisted = asRecord(persistedCopy());
    for (const field of CONFIG_FIELDS_OWNED_ELSEWHERE) {
      expect(persisted[field]).not.toEqual(mine[field]);
      expect(asRecord(merged)[field]).toEqual(persisted[field]);
    }
  });

  it("keeps what this form owns, including against a value changed elsewhere", () => {
    const merged = mergeConfigSave(mineCopy(), persistedCopy());
    expect(merged.model).toBe("picked-in-form");
    expect(merged.system_message).toBe("edited in form");
  });

  /**
   * The regression this module exists for: the prompt editor used to spread its
   * own copy and restore only two of the three fields, so a tool ticked while
   * Settings was open was written back as the old selection.
   */
  it("does not roll back a tool selection when the prompt editor saves", () => {
    const saved = mergeConfigSave(
      { ...mineCopy(), system_message: "new prompt" },
      persistedCopy()
    );
    expect(saved.system_message).toBe("new prompt");
    expect(saved.selected_tools).toEqual(["chosen_in_tools_panel"]);
  });

  it("writes the values the backend stores when the document has none", () => {
    const persisted = baseConfig();
    const merged = mergeConfigSave(mineCopy(), persisted);
    expect(merged.chat_background).toBeNull();
    expect(merged.selected_tools).toEqual([]);
    // The form no longer renders the plugin switch, so its copy must not
    // resurrect a stale "on" over a document that has no such field.
    expect(merged.plugins_enabled).toBe(false);
  });

  it("lets the caller re-apply a rule to a field it re-read", () => {
    const merged = mergeConfigSave(mineCopy(), persistedCopy(), {
      selected_tools: ["chosen_in_tools_panel", "forced_by_self_evolution"],
    });
    expect(merged.selected_tools).toEqual([
      "chosen_in_tools_panel",
      "forced_by_self_evolution",
    ]);
  });
});

describe("patchConfigSave", () => {
  /**
   * The tools panel's failure mode: it held the config it loaded on mount and
   * wrote the whole document back on every toggle, undoing whatever Settings
   * had saved in between.
   */
  it("keeps every field it was not asked to change, even one changed elsewhere", () => {
    const saved = patchConfigSave({ selected_tools: ["ticked"] }, persistedCopy());
    expect(saved.selected_tools).toEqual(["ticked"]);
    expect(saved.system_message).toBe("on disk");
    expect(saved.model).toBe("changed-elsewhere");
    expect(saved.workspace_dir).toBe("/current/workspace");
  });

  it("returns the document untouched when there is nothing to own", () => {
    expect(patchConfigSave({}, persistedCopy())).toEqual(persistedCopy());
  });
});
