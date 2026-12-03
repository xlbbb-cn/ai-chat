#!/usr/bin/env python3
"""Check the tool-kind icon inks against every card tint, and against each other.

@description: Reads the colour tokens straight out of src/App.css (no hardcoded
              values), composites each theme's `--c-card-tool` over that theme's
              `--c-bg`, then reports (a) the WCAG contrast of every
              `--c-kind-*` ink on the three palettes' tool cards, and (b) the
              pairwise OKLab ΔE between those inks inside one theme.
@usage:       python scripts/kind-ink-check.py [path/to/App.css]
              Exit code 1 when a ratio is below 3.0 or a ΔE below the threshold,
              so it can gate a commit that adds a new kind hue.
              Run it before adding a `--c-kind-*` value, not after: the numbers
              decide whether a kind gets its own hue or shares one (docs/agents/DESIGN.md
              § Tool-kind hues).

Thresholds: contrast >= 3.0 (WCAG non-text graphics) and ΔE >= 0.06 between any
two inks of the same theme (the smallest separation still readable at 11px).
"""

import itertools
import re
import sys
from pathlib import Path

DEFAULT_CSS = "src/App.css"
PALETTES = ("default", "cream", "macaron")
KIND_PREFIX = "--c-kind-"
# Inks a row already uses for something else: the status dot (success / danger /
# warning), the skipped dot and the `other` glyph (muted), a link, and the card's
# own 2px rule, which sits right next to the glyph. A kind hue that lands on one
# of these reads as that state — the bug that made a sub-agent row look written
# in macaron, where the accent is pink and the card rule green.
SEMANTIC = (
    "--c-accent-text",
    "--c-card-tool-rule",
    "--c-danger",
    "--c-muted",
    "--c-success",
    "--c-warning",
)
MIN_CONTRAST = 3.0
MIN_DELTA_E = 0.06
# Looser than the kind-to-kind bar: a semantic ink and a kind glyph are never the
# same mark, so a near miss is a legibility risk rather than a misreading.
MIN_SEMANTIC_DELTA_E = 0.05


def read_blocks(css: str) -> dict[str, dict[str, str]]:
    """Map a selector to its declared custom properties (last block wins)."""
    # Comments sit between blocks and would otherwise end up glued to the next
    # selector, so a `[data-palette="cream"]` lookup would miss its own block.
    css = re.sub(r"/\*.*?\*/", "", css, flags=re.S)
    out: dict[str, dict[str, str]] = {}
    for selector, body in re.findall(r"([^{}]+)\{([^{}]*)\}", css):
        decls: dict[str, str] = {}
        for name, value in re.findall(r"(--[a-z0-9-]+)\s*:\s*([^;]+);", body):
            decls[name.strip()] = value.strip()
        key = " ".join(selector.split())
        out[key] = {**out.get(key, {}), **decls}
    return out


def parse_colour(value: str) -> tuple[float, float, float, float] | None:
    """`#rgb` / `#rrggbb` / `rgba(r,g,b,a)` → (r, g, b, a); None if not a literal."""
    value = value.strip()
    m = re.fullmatch(r"#([0-9a-fA-F]{3})", value)
    if m:
        r, g, b = (int(c * 2, 16) for c in m.group(1))
        return (r, g, b, 1.0)
    m = re.fullmatch(r"#([0-9a-fA-F]{6})", value)
    if m:
        h = m.group(1)
        return (int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16), 1.0)
    m = re.fullmatch(r"rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)\s*(?:,\s*([\d.]+)\s*)?\)", value)
    if m:
        r, g, b = (float(m.group(i)) for i in (1, 2, 3))
        a = float(m.group(4)) if m.group(4) else 1.0
        return (r, g, b, a)
    return None


def resolve(value: str, decls: dict[str, str], depth: int = 4) -> str:
    """Follow `var(--x)` through the same block, so a token that aliases
    another token (`--c-card-tool: var(--c-surface)`) still measures."""
    value = value.strip()
    m = re.fullmatch(r"var\(\s*(--[a-z0-9-]+)\s*\)", value)
    while m and depth > 0:
        value = decls.get(m.group(1), "").strip()
        m = re.fullmatch(r"var\(\s*(--[a-z0-9-]+)\s*\)", value)
        depth -= 1
    return value


def over(top: tuple, bottom: tuple) -> tuple[float, float, float]:
    """Alpha-composite `top` onto `bottom` (both opaque results)."""
    a = top[3]
    return tuple(top[i] * a + bottom[i] * (1 - a) for i in range(3))


def lin(c: float) -> float:
    c = c / 255
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def luminance(rgb) -> float:
    r, g, b = (lin(c) for c in rgb[:3])
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def contrast(a, b) -> float:
    la, lb = luminance(a), luminance(b)
    hi, lo = max(la, lb), min(la, lb)
    return (hi + 0.05) / (lo + 0.05)


def oklab(rgb) -> tuple[float, float, float]:
    r, g, b = (lin(c) for c in rgb[:3])
    l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b
    m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b
    s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b
    l, m, s = (v ** (1 / 3) if v > 0 else -((-v) ** (1 / 3)) for v in (l, m, s))
    return (
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    )


def delta_e(a, b) -> float:
    return sum((x - y) ** 2 for x, y in zip(oklab(a), oklab(b))) ** 0.5


def theme_selector(dark: bool, palette: str) -> str:
    """The block selector App.css uses for one (theme, palette) combination."""
    parts = ""
    if dark:
        parts += '[data-theme="dark"]'
    if palette != "default":
        parts += f'[data-palette="{palette}"]'
    return parts or ":root"


def main() -> int:
    css_path = Path(sys.argv[1] if len(sys.argv) > 1 else DEFAULT_CSS)
    blocks = read_blocks(css_path.read_text(encoding="utf-8"))

    root = blocks.get(":root", {})
    dark = {**root, **blocks.get('[data-theme="dark"]', {})}
    kind_names = sorted(n for n in root if n.startswith(KIND_PREFIX))
    if not kind_names:
        print(f"no {KIND_PREFIX}* token found in :root of {css_path}")
        return 1

    failed = False
    for dark_mode, base in ((False, root), (True, dark)):
        label = "dark " if dark_mode else "light"
        print(f"\n=== {label}theme ===")
        inks: dict[str, tuple] = {}
        for name in kind_names:
            colour = parse_colour(base.get(name, ""))
            if colour is None:
                print(f"  {name}: not a literal colour ({base.get(name)!r}) — skipped")
                continue
            inks[name] = colour

        for palette in PALETTES:
            merged = {**base, **blocks.get(theme_selector(dark_mode, palette), {})}
            bg = parse_colour(resolve(merged.get("--c-bg", ""), merged))
            card = parse_colour(resolve(merged.get("--c-card-tool", ""), merged))
            if bg is None or card is None:
                print(f"  {palette}: --c-bg / --c-card-tool unreadable — skipped")
                continue
            tint = over(card, bg) if card[3] < 1 else card[:3]
            row = []
            for name, ink in inks.items():
                ratio = contrast(over(ink, tint) if ink[3] < 1 else ink[:3], tint)
                mark = "" if ratio >= MIN_CONTRAST else "  <-- FAIL"
                if ratio < MIN_CONTRAST:
                    failed = True
                row.append(f"{name.replace(KIND_PREFIX, '')}={ratio:.2f}{mark}")
            print(f"  {palette:8s} card #{'%02X%02X%02X' % tuple(round(c) for c in tint)}  "
                  + "  ".join(row))

        pairs = []
        for a, b in itertools.combinations(inks.items(), 2):
            d = delta_e(a[1], b[1])
            pairs.append((d, a[0], b[0]))
            if d < MIN_DELTA_E:
                failed = True
        pairs.sort()
        print(f"  closest pairs (ΔE, min {MIN_DELTA_E}):")
        for d, a, b in pairs[:4]:
            flag = "  <-- FAIL" if d < MIN_DELTA_E else ""
            print(f"    {a.replace(KIND_PREFIX, ''):8s} vs {b.replace(KIND_PREFIX, ''):8s} {d:.3f}{flag}")

        cross = []
        for name, ink in inks.items():
            for semantic in SEMANTIC:
                other_ink = parse_colour(base.get(semantic, ""))
                if other_ink is None:
                    continue
                d = delta_e(ink, other_ink)
                cross.append((d, name, semantic))
                if d < MIN_SEMANTIC_DELTA_E:
                    failed = True
        cross.sort()
        print(f"  closest to a status ink (ΔE, min {MIN_SEMANTIC_DELTA_E}):")
        for d, a, b in cross[:3]:
            flag = "  <-- FAIL" if d < MIN_SEMANTIC_DELTA_E else ""
            print(f"    {a.replace(KIND_PREFIX, ''):8s} vs {b:20s} {d:.3f}{flag}")

    print("\nresult:", "FAIL" if failed else "ok")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
