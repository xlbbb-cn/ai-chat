import { describe, expect, it } from "vitest";

import {
  BUILTIN_SLASH_COMMANDS,
  builtinSlashCommand,
  builtinSlashCommandOf,
  builtinSlashOptions,
  isBuiltinCommandName,
} from "./slashCommands";
import { skillTokensIn } from "./slashMention";

describe("built-in slash commands", () => {
  it("recognises a command only when its token is the whole draft", () => {
    expect(builtinSlashCommandOf("/plan")?.name).toBe("plan");
    expect(builtinSlashCommandOf("  /research \n")?.name).toBe("research");
    // Full-width slash and upper case work too.
    expect(builtinSlashCommandOf("／PLAN")?.name).toBe("plan");

    // A command with prose around it is a normal message, not a command.
    expect(builtinSlashCommandOf("/plan explain this")).toBeNull();
    expect(builtinSlashCommandOf("/planet")).toBeNull();
    expect(builtinSlashCommandOf("plan")).toBeNull();
    expect(builtinSlashCommandOf("")).toBeNull();
  });

  it("maps names case-insensitively and knows the shadowing predicate", () => {
    expect(builtinSlashCommand("Plan")?.name).toBe("plan");
    expect(builtinSlashCommand("research")?.name).toBe("research");
    expect(builtinSlashCommand("planner")).toBeUndefined();
    expect(isBuiltinCommandName("plan")).toBe(true);
    expect(isBuiltinCommandName("planner")).toBe(false);
    expect(BUILTIN_SLASH_COMMANDS.map((c) => c.name)).toEqual(["plan", "research"]);
  });

  it("offers the commands in the `/` popup, filtered by the query", () => {
    const t = (key: string) => key;
    expect(builtinSlashOptions("", t).map((o) => o.name)).toEqual(["plan", "research"]);
    expect(builtinSlashOptions("re", t).map((o) => o.name)).toEqual(["research"]);
    expect(builtinSlashOptions("q", t)).toEqual([]);
    expect(builtinSlashOptions("plan", t)[0].description).toBe(
      "app.planMode.commandDescription",
    );
  });

  it("shadows a same-named skill: the name never counts as a skill token", () => {
    // The caller filters known skill names through `isBuiltinCommandName`.
    const knownSkills = ["plan", "research", "planner"].filter(
      (name) => !isBuiltinCommandName(name),
    );
    expect(skillTokensIn("/plan /research /planner", knownSkills)).toEqual(["planner"]);
  });
});
