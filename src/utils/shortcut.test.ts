import { describe, expect, it } from "vitest";
import {
  DEFAULT_MIC_SHORTCUT,
  formatShortcut,
  isModifierKey,
  matchesShortcut,
  parseShortcut,
  shortcutFromKeyboardEvent,
  type ShortcutKeyEvent,
} from "./shortcut";

function keyEvent(overrides: Partial<ShortcutKeyEvent>): ShortcutKeyEvent {
  return {
    key: "",
    code: "",
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    metaKey: false,
    ...overrides,
  };
}

describe("shortcut parsing", () => {
  it("parses the default chord and canonicalises casing / order", () => {
    expect(DEFAULT_MIC_SHORTCUT).toBe("Ctrl+M");
    expect(parseShortcut("Ctrl+M")).toEqual({
      ctrl: true,
      alt: false,
      shift: false,
      meta: false,
      key: "M",
    });
    expect(formatShortcut(parseShortcut("shift + ctrl + m")!)).toBe("Ctrl+Shift+M");
    expect(formatShortcut(parseShortcut("shift + command + option + f12")!)).toBe(
      "Alt+Shift+Meta+F12",
    );
  });

  it("accepts named keys and rejects chords that would steal typing", () => {
    expect(parseShortcut("Alt+Space")?.key).toBe("Space");
    expect(parseShortcut("Ctrl+ArrowUp")?.key).toBe("ArrowUp");
    expect(parseShortcut("Ctrl+F2")?.key).toBe("F2");

    expect(parseShortcut("")).toBeNull();
    expect(parseShortcut("   ")).toBeNull();
    expect(parseShortcut("M")).toBeNull();
    expect(parseShortcut("Shift+M")).toBeNull();
    expect(parseShortcut("Ctrl+?")).toBeNull();
    expect(parseShortcut("Ctrl+M+N")).toBeNull();
    expect(parseShortcut("Ctrl+F13")).toBeNull();
    expect(parseShortcut("Ctrl+")).toBeNull();
  });
});

describe("shortcut matching", () => {
  const chord = parseShortcut("Ctrl+M")!;

  it("matches the exact modifier set and physical key", () => {
    expect(matchesShortcut(keyEvent({ key: "m", code: "KeyM", ctrlKey: true }), chord)).toBe(true);
    // Extra Shift is a different chord.
    expect(
      matchesShortcut(keyEvent({ key: "M", code: "KeyM", ctrlKey: true, shiftKey: true }), chord),
    ).toBe(false);
    expect(matchesShortcut(keyEvent({ key: "m", code: "KeyN", ctrlKey: true }), chord)).toBe(
      false,
    );
    expect(matchesShortcut(keyEvent({ key: "m", code: "KeyM" }), chord)).toBe(false);
  });

  it("records a chord from a keyboard event", () => {
    expect(
      shortcutFromKeyboardEvent(keyEvent({ key: "Control", code: "ControlLeft", ctrlKey: true })),
    ).toBeNull();
    const recorded = shortcutFromKeyboardEvent(
      keyEvent({ key: "m", code: "KeyM", ctrlKey: true, shiftKey: true }),
    );
    expect(recorded).toEqual({
      ctrl: true,
      alt: false,
      shift: true,
      meta: false,
      key: "M",
    });
    expect(formatShortcut(recorded!)).toBe("Ctrl+Shift+M");
    expect(
      shortcutFromKeyboardEvent(keyEvent({ key: "?", code: "Slash", ctrlKey: true })),
    ).toBeNull();
    expect(
      shortcutFromKeyboardEvent(keyEvent({ key: "m", code: "KeyM" })),
    ).toBeNull();
    expect(
      shortcutFromKeyboardEvent(keyEvent({ key: "F2", code: "F2", altKey: true })),
    ).toEqual({ ctrl: false, alt: true, shift: false, meta: false, key: "F2" });
  });

  it("identifies bare modifier keys", () => {
    expect(isModifierKey({ key: "Shift" })).toBe(true);
    expect(isModifierKey({ key: "m" })).toBe(false);
  });
});
