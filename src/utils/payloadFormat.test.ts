import { describe, expect, it } from "vitest";

import { formatPayload } from "./payloadFormat";

describe("formatPayload", () => {
  it("lays a JSON object out one member per line", () => {
    const text = '{"action":"read","path":"src/App.tsx","start_line":1}';
    expect(formatPayload(text)).toBe(
      ['{', '  "action": "read",', '  "path": "src/App.tsx",', '  "start_line": 1', "}"].join("\n"),
    );
  });

  it("decodes a `\\n` inside a string into a real line break", () => {
    // The point of the formatter: a command or a file body reads as the lines
    // it is, not as one line carrying `\n` sequences.
    const text = '{"action":"write","path":"a.ts","content":"line 1\\nline 2"}';
    expect(formatPayload(text)).toBe(
      [
        "{",
        '  "action": "write",',
        '  "path": "a.ts",',
        '  "content": "line 1',
        'line 2"',
        "}",
      ].join("\n"),
    );
  });

  it("keeps nested arrays and objects, and empty containers on one line", () => {
    const text = '{"a":{},"b":[],"c":[1,"two"],"d":{"e":true,"f":null}}';
    expect(formatPayload(text)).toBe(
      [
        "{",
        '  "a": {},',
        '  "b": [],',
        '  "c": [',
        "    1,",
        '    "two"',
        "  ],",
        '  "d": {',
        '    "e": true,',
        '    "f": null',
        "  }",
        "}",
      ].join("\n"),
    );
  });

  it("decodes quotes, tabs, backslashes and \\u escapes", () => {
    const text = '{"code":"echo \\"hi\\"\\t\\u0041\\\\"}';
    expect(formatPayload(text)).toBe(['{', '  "code": "echo "hi"\tA\\"', "}"].join("\n"));
  });

  it("still lays out a payload the backend clipped with an ellipsis", () => {
    const clipped = '{"action":"write","path":"a.ts","content":"line 1\\nline 2…';
    expect(formatPayload(clipped)).toBe(
      ['{', '  "action": "write",', '  "path": "a.ts",', '  "content": "line 1', "line 2…"].join(
        "\n",
      ),
    );
  });

  it("leaves text that is not JSON alone", () => {
    expect(formatPayload("Exit code: 1")).toBe("Exit code: 1");
    expect(formatPayload("STDOUT:\nhello\nworld")).toBe("STDOUT:\nhello\nworld");
    // Starts with `{`, but it is a code snippet, not JSON — and not clipped, so
    // there is no payload to recover.
    const snippet = "{\n  int x;\n}";
    expect(formatPayload(snippet)).toBe(snippet);
  });

  it("leaves a clipped text alone when it does not open like JSON", () => {
    const clippedCode = "{\n  int x = 1;…";
    expect(formatPayload(clippedCode)).toBe(clippedCode);
  });

  it("passes an empty string through", () => {
    expect(formatPayload("")).toBe("");
  });
});
