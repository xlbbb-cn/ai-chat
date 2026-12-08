#!/usr/bin/env python3
"""Check that every event the backend emits is either listened to or declared.

`src-tauri/src/events.rs` holds the wire names as constants; the frontend passes
the same strings to `listen("...")`. The link is a string on both sides, so
nothing but this script notices when one half is renamed — the symptom is a
panel that silently stops updating.

Some events are emitted only for the plugin bus (`events::emit` also feeds
`plugins::bridge::publish`) and never reach a webview listener. Those are
declared in `scripts/baselines/plugin-only-events.txt`: an undeclared silent
event fails, a declared one that gained a listener is reported as stale.

  python3 scripts/event-drift.py            gate on undeclared silent events
  python3 scripts/event-drift.py --update   rewrite the declaration file

Exit code 1 when the gate fails.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EVENTS_RS = ROOT / "src-tauri" / "src" / "events.rs"
SRC = ROOT / "src"
ALLOWLIST = ROOT / "scripts" / "baselines" / "plugin-only-events.txt"

CONST_RE = re.compile(r'pub const ([A-Z0-9_]+): &str = "([^"]+)"')


def constants() -> dict[str, str]:
    return dict(CONST_RE.findall(EVENTS_RS.read_text(encoding="utf-8")))


def frontend_text() -> str:
    chunks = []
    for path in SRC.rglob("*"):
        if path.suffix in (".ts", ".tsx"):
            chunks.append(path.read_text(encoding="utf-8", errors="replace"))
    return "\n".join(chunks)


def declared() -> set[str]:
    if not ALLOWLIST.exists():
        return set()
    out = set()
    for line in ALLOWLIST.read_text(encoding="utf-8").splitlines():
        line = line.split("#", 1)[0].strip()
        if line:
            out.add(line)
    return out


def write_allowlist(names: set[str]) -> None:
    ALLOWLIST.parent.mkdir(parents=True, exist_ok=True)
    header = (
        "# Events the backend emits for the plugin bus only: `events::emit` fans\n"
        "# out to `plugins::bridge::publish`, and no webview listens for these.\n"
        "# Adding one here is a decision, not a cleanup — a *new* entry means a\n"
        "# listener is missing somewhere. Regenerate with:\n"
        "#   python3 scripts/event-drift.py --update\n"
    )
    body = "".join(f"{name}\n" for name in sorted(names))
    ALLOWLIST.write_text(header + body, encoding="utf-8")


def main() -> int:
    consts = constants()
    ts = frontend_text()
    silent = {name for name, wire in consts.items() if f'"{wire}"' not in ts}

    if "--update" in sys.argv[1:]:
        write_allowlist(silent)
        print(f"wrote {ALLOWLIST.relative_to(ROOT)} with {len(silent)} event(s)")
        return 0

    expected = declared()
    new = sorted(silent - expected)
    stale = sorted(expected - silent)

    print(f"event constants:            {len(consts)}")
    print(f"no webview listener:        {len(silent)}")
    print(f"declared plugin-only:       {len(expected)}")

    if stale:
        print("\nstale declarations (now listened to — drop them from the baseline):")
        for name in stale:
            print(f"  {name}")

    if new:
        print("\nFAIL — emitted but nobody listens and nothing declares it:", file=sys.stderr)
        for name in new:
            print(f"  {name} = {consts[name]!r}", file=sys.stderr)
        print(
            "\nAdd the missing frontend listener, or declare it plugin-only in\n"
            f"{ALLOWLIST.relative_to(ROOT)} (see --update).",
            file=sys.stderr,
        )
        return 1

    print("\nOK — every silent event is a declared one.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
