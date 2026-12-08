#!/usr/bin/env python3
"""Compare the Tauri command surface with the hand-written frontend client.

Rust side: the wire names inside `generate_handler![...]` in `src-tauri/src/lib.rs`.
TS side:  the names passed to `invoke("...")` anywhere under `src/`.

A name the frontend calls but nothing registers is a runtime failure in the
user's hands ("command not found"), and `tsc` cannot see it — the call is a
string. That direction is the gate. The other direction (registered but never
called from a view) is normal: a command may exist only for plugins or for a
second window, so it is reported, never enforced.

  python3 scripts/ipc-check.py             gate on unregistered invokes
  python3 scripts/ipc-check.py --verbose   also list the unused handlers

Exit code 1 when the gate fails, so CI can run it directly.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LIB = ROOT / "src-tauri" / "src" / "lib.rs"
SRC = ROOT / "src"

INVOKE_RE = re.compile(r"""invoke\s*(?:<[^>]*>)?\s*\(\s*["'`]([A-Za-z0-9_]+)["'`]""")


def registered_commands() -> set[str]:
    """Every fn path inside the one `generate_handler!` invocation, last segment."""
    text = LIB.read_text(encoding="utf-8")
    open_at = text.index("generate_handler![")
    i = open_at + len("generate_handler![")
    depth = 1
    while i < len(text) and depth:
        ch = text[i]
        if ch == "[":
            depth += 1
        elif ch == "]":
            depth -= 1
        i += 1
    block = text[open_at + len("generate_handler![") : i - 1]

    names = set()
    # Line by line, and strip the comment *before* splitting on commas: a
    # comment holding a comma ("folders, backups, PDF export") would otherwise
    # break into fragments, and one holding none would swallow the entry that
    # follows it.
    for line in block.splitlines():
        line = line.split("//", 1)[0]
        for entry in line.split(","):
            entry = entry.strip()
            if not entry:
                continue
            name = entry.rsplit("::", 1)[-1].strip()
            if re.fullmatch(r"[A-Za-z0-9_]+", name):
                names.add(name)
    return names


def invoked_commands() -> set[str]:
    names = set()
    for path in SRC.rglob("*"):
        if path.suffix not in (".ts", ".tsx"):
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        names.update(INVOKE_RE.findall(text))
    return names


def main() -> int:
    verbose = "--verbose" in sys.argv[1:]
    registered = registered_commands()
    invoked = invoked_commands()

    unregistered = sorted(invoked - registered)
    unused = sorted(registered - invoked)

    print(f"registered in generate_handler!: {len(registered)}")
    print(f"invoked from src/:               {len(invoked)}")
    print(f"called but not registered:       {len(unregistered)}")
    print(f"registered but never invoked:    {len(unused)}")

    if verbose:
        print("\nregistered, no view calls it (plugin / second window / test only):")
        for name in unused:
            print(f"  {name}")

    if unregistered:
        print("\nFAIL — these invokes can never resolve:", file=sys.stderr)
        for name in unregistered:
            print(f"  {name}", file=sys.stderr)
        return 1
    print("\nOK — every invoke() resolves to a registered command.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
