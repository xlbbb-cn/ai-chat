import { describe, expect, it } from "vitest";

import { ansiClasses, ansiRuns, stripAnsi } from "./ansi";

/** The escape a terminal writes, spelled out so the tests read as text. */
const ESC = "\u001b";

describe("ansiRuns", () => {
  it("leaves text without an escape as one unstyled run", () => {
    expect(ansiRuns("Exit code: 1")).toEqual([{ text: "Exit code: 1", style: null }]);
    expect(ansiRuns("")).toEqual([]);
  });

  it("reads the reverse-video highlight Select-String writes around a match", () => {
    // `ipconfig | Select-String -Pattern 'adapter'` on pwsh 7 — the sequence
    // that used to leave `[7m` standing in the inspector's output.
    const line = `Ethernet ${ESC}[7madapter${ESC}[0m iNode VPN:`;
    expect(ansiRuns(line)).toEqual([
      { text: "Ethernet ", style: null },
      { text: "adapter", style: { reverse: true } },
      { text: " iNode VPN:", style: null },
    ]);
  });

  it("reads a bold colour, and a compound one", () => {
    expect(ansiRuns(`${ESC}[33;1m警告: careful${ESC}[0m`)).toEqual([
      { text: "警告: careful", style: { fg: "yellow", bold: true } },
    ]);
    // Format-Hex's header: green, bold and italic in one sequence.
    expect(ansiRuns(`${ESC}[32;1;3mx${ESC}[0m`)[0].style).toEqual({
      fg: "green",
      bold: true,
      italic: true,
    });
  });

  it("turns attributes off only when their own off code arrives", () => {
    const runs = ansiRuns(`${ESC}[1;31mA${ESC}[22mB${ESC}[39mC${ESC}[0mD`);
    expect(runs).toEqual([
      { text: "A", style: { fg: "red", bold: true } },
      { text: "B", style: { fg: "red" } },
      // `C` was already unstyled when the full reset arrived, so `D` continues
      // the same run.
      { text: "CD", style: null },
    ]);
  });

  it("reads the bright half of the palette and a background", () => {
    expect(ansiRuns(`${ESC}[91;104mx${ESC}[0m`)[0].style).toEqual({
      fg: "red",
      fgBright: true,
      bg: "blue",
      bgBright: true,
    });
  });

  it("maps the first sixteen 256-colour codes and lets the rest leave the ink", () => {
    expect(ansiRuns(`${ESC}[38;5;9mx${ESC}[0m`)[0].style).toEqual({ fg: "red", fgBright: true });
    expect(ansiRuns(`${ESC}[38;5;196mx${ESC}[0m`)[0].style).toEqual(null);
    expect(ansiRuns(`${ESC}[48;2;255;0;0mx${ESC}[0m`)[0].style).toEqual(null);
    // A colour it cannot name keeps the one it found.
    expect(ansiRuns(`${ESC}[31m${ESC}[38;5;196mX${ESC}[0m`)[0].style).toEqual({ fg: "red" });
  });

  it("drops the sequences that only move a cursor or name a window", () => {
    const text = `a${ESC}[2Kb${ESC}[?25lc${ESC}]0;title${"\u0007"}d${ESC}(Be`;
    expect(ansiRuns(text)).toEqual([{ text: "abcde", style: null }]);
  });

  it("drops a sequence the stored clip cut in half", () => {
    // `clip` cuts at a character count, so the head can end mid-sequence.
    expect(ansiRuns(`Exit code: 1${ESC}[3`)).toEqual([{ text: "Exit code: 1", style: null }]);
    expect(ansiRuns(`abc${ESC}[`)).toEqual([{ text: "abc", style: null }]);
    expect(ansiRuns(`abc${ESC}`)).toEqual([{ text: "abc", style: null }]);
  });

  it("merges text that continues in the same style", () => {
    expect(ansiRuns(`${ESC}[31mA${ESC}[31mB`)).toEqual([{ text: "AB", style: { fg: "red" } }]);
  });

  it("keeps the text of an unterminated colour to the end of the clip", () => {
    expect(ansiRuns(`a${ESC}[31mred`)).toEqual([
      { text: "a", style: null },
      { text: "red", style: { fg: "red" } },
    ]);
  });
});

describe("stripAnsi", () => {
  it("keeps every word and drops every sequence", () => {
    const text = `${ESC}[32;1mOffset${ESC}[0m\r\n${ESC}[7madapter${ESC}[0m`;
    expect(stripAnsi(text)).toBe("Offset\r\nadapter");
    expect(stripAnsi("Exit code: 1")).toBe("Exit code: 1");
  });
});

describe("ansiClasses", () => {
  it("names the colour, its brightness and the attributes", () => {
    expect(ansiClasses({ fg: "green", bold: true })).toBe("ansi-fg-green ansi-bold");
    expect(ansiClasses({ fg: "cyan", fgBright: true, underline: true })).toBe(
      "ansi-fg-bright-cyan ansi-underline",
    );
    expect(ansiClasses({})).toBe("");
  });

  it("swaps ink and fill for reverse video", () => {
    // A lone `ESC [ 7 m`: a bar of ink carrying the canvas colour.
    expect(ansiClasses({ reverse: true })).toBe("ansi-fg-canvas ansi-bg-ink");
    expect(ansiClasses({ fg: "red", reverse: true })).toBe("ansi-fg-canvas ansi-bg-red");
    expect(ansiClasses({ bg: "blue", reverse: true })).toBe("ansi-fg-blue ansi-bg-ink");
  });

  it("puts a fill's text on the canvas colour when no colour was named", () => {
    expect(ansiClasses({ bg: "red" })).toBe("ansi-bg-red ansi-on-fill");
  });

  it("keeps the muted ink for dim alone", () => {
    expect(ansiClasses({ dim: true })).toBe("ansi-dim");
  });
});
