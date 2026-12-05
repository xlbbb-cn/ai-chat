"""@description: Rebuild the bundled UI webfonts (Inter latin + the two MiSans CJK slices) from the upstream packages.
@usage: python scripts/build-fonts.py [--source-dir .data/tmp/fonts] [--check] [--reslice-from PATH]

The app ships four subset woff2 files in src/assets/fonts:

  inter-var-latin.woff2         Inter 4.1 variable, latin subset (wght 100-900, opsz 14-32)
  inter-var-italic-latin.woff2  the same for italics
  misans-var-cn-core.woff2      MiSans variable (wght 150-700), the characters the app's
                                own Chinese text uses (~760 KB)
  misans-var-cn-tail.woff2      the rest of the Chinese coverage (~2.8 MB)

Chinese coverage is GB2312 (6763) + Big5 level 1 (5495) + every CJK/fullwidth
character the app's own i18n catalogues contain, so the three shipped locales
render from MiSans. Anything outside that set falls through to the system CJK
stack (see --font-sans in src/App.css) rather than showing a tofu box.

Why two Chinese files: the whole set was one 3.5 MB file, and a desktop webview
reads a font file the first time a character from it is painted. Splitting it by
`unicode-range` means a session reads the ~760 KB core for its UI chrome and for
running text, and pays for the 2.8 MB tail only when a rarer character shows up.
The split is a partition — same outlines, same axis, every character in exactly
one file — so the rendering is identical once both are loaded. The @font-face
rules are generated into src/assets/fonts/misans-slices.css from the files
themselves (never hand-written), and the script re-reads both outputs to verify
the partition before it finishes.

Core membership is derived, not guessed: the characters covering
MISANS_CORE_COVERAGE of the Chinese text this repo contains (docs, i18n
catalogues, sources), plus every character the UI catalogues use, plus the
punctuation and symbol blocks. Runs closer than MISANS_CORE_GAP codepoints are
merged into one range, because `unicode-range` is written range by range: a
scattered set would cost more CSS than the font it saves.

Sources (not in the repo, ~260 MB together):
  Inter 4.1  https://rsms.me/inter/download/  -> web/InterVariable.woff2, web/InterVariable-Italic.woff2, LICENSE.txt
  MiSans     https://hyperos.mi.com/font/zh/download/  -> 可变字体/MiSansVF.ttf

Extract the three files into .data/tmp/fonts/ then run this script:

  unzip Inter-4.1.zip 'web/InterVariable*.woff2' 'LICENSE.txt'
  unzip MiSans.zip '可变字体/MiSansVF.ttf'

Requires fontTools + brotli:  uv pip install fonttools brotli

--reslice-from re-cuts the MiSans slices from an already built master subset, so
changing the split needs neither the 260 MB download nor a re-subset of the full
font. The master is an intermediate (not committed); restore the pre-split file
with `git log --diff-filter=D --oneline -- src/assets/fonts/misans-var-cn.woff2`
if you need it:

  python scripts/build-fonts.py --reslice-from <path to misans master woff2>
"""

from __future__ import annotations

import argparse
import glob
import os
import subprocess
import sys
import time
from collections import Counter

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
DEFAULT_SOURCE = os.path.join(ROOT, ".data", "tmp", "fonts")
OUT_DIR = os.path.join(ROOT, "src", "assets", "fonts")
BUILD_DIR = os.path.join(ROOT, ".data", "tmp", "font-build")

INTER_SOURCE = "InterVariable.woff2"
INTER_ITALIC_SOURCE = "InterVariable-Italic.woff2"
MISANS_SOURCE = "MiSansVF.ttf"

# Latin-1 + Latin Extended-A + general punctuation + the handful of symbols a
# chat UI actually prints (arrows, quotes, currency, comparison signs).
INTER_UNICODES = (
    "U+0020-007E,U+00A0-00FF,U+0100-017F,U+2000-206F,U+20AC,U+2122,U+00B7,"
    "U+2190-2193,U+2260,U+2264,U+2265,U+00D7,U+2212"
)

# MiSans also carries the symbol blocks, so a glyph Inter does not have
# (①, ★, ✓, →…) still comes from the same family instead of the OS default.
SYMBOLS = [chr(c) for c in range(0x2000, 0x2070)]
SYMBOLS += [chr(c) for c in range(0x2190, 0x2200)]
SYMBOLS += [chr(c) for c in range(0x2460, 0x2500)]
SYMBOLS += [chr(c) for c in range(0x25A0, 0x2800)]
PUNCT = [chr(c) for c in range(0x3000, 0x3040)] + [chr(c) for c in range(0xFF00, 0xFFF0)]
PUNCT += list("\u2018\u2019\u201c\u201d\u2026\u2014\u00b7")
LATIN = [chr(c) for c in range(0x20, 0x7F)] + [chr(c) for c in range(0xA0, 0x100)]

# The codepoint blocks the MiSans family claims at all. The slices partition the
# characters the font actually carries inside these blocks; anything outside
# them was never reachable through `@font-face` and is dropped.
MISANS_BLOCKS = [
    (0x2000, 0x2BFF), (0x2E80, 0x33FF), (0x3400, 0x4DBF), (0x4E00, 0x9FFF),
    (0xF900, 0xFAFF), (0xFE30, 0xFE4F), (0xFF00, 0xFFEF), (0x20000, 0x2FA1F),
]
MISANS_CORE_COVERAGE = 0.99
MISANS_CORE_GAP = 8
MISANS_LAYOUT_FEATURES = "kern,liga,calt,ccmp,locl,mark,mkmk"
MISANS_SLICES_CSS = "misans-slices.css"


def gb2312() -> list[str]:
    chars = []
    for row in range(0xB0, 0xF8):
        for col in range(0xA1, 0xFF):
            try:
                chars.append(bytes([row, col]).decode("gb2312"))
            except UnicodeDecodeError:
                pass
    return chars


def big5_level1() -> list[str]:
    chars = []
    for row in range(0xA4, 0xC7):
        for col in range(0x40, 0xFF):
            try:
                chars.append(bytes([row, col]).decode("big5"))
            except UnicodeDecodeError:
                pass
    return chars


def i18n_corpus() -> list[str]:
    """Every CJK / fullwidth character the shipped i18n catalogues contain."""
    seen: set[str] = set()
    for path in glob.glob(os.path.join(ROOT, "src", "i18n", "messages", "*.ts")):
        with open(path, encoding="utf-8") as fh:
            for ch in fh.read():
                cp = ord(ch)
                if 0x2E80 <= cp <= 0x9FFF or 0xF900 <= cp <= 0xFAFF or 0xFF00 <= cp <= 0xFFEF:
                    seen.add(ch)
    return sorted(seen)


def app_text_counter() -> Counter:
    """CJK characters of the repo's own prose, with their counts.

    The app's Chinese lives in three places: the UI catalogues, the docs and the
    comments. That is the best offline sample of what this product actually
    paints, so the core slice is derived from it instead of from a frequency
    list nobody can re-derive here.
    """
    counter: Counter[str] = Counter()
    paths = (
        glob.glob(os.path.join(ROOT, "docs", "**", "*.md"), recursive=True)
        + glob.glob(os.path.join(ROOT, "src", "i18n", "messages", "*.ts"))
        + glob.glob(os.path.join(ROOT, "src", "**", "*.tsx"), recursive=True)
        + glob.glob(os.path.join(ROOT, "src", "**", "*.ts"), recursive=True)
        + [os.path.join(ROOT, n) for n in ("CHANGELOG.md", "README.md")]
    )
    for path in paths:
        try:
            with open(path, encoding="utf-8") as fh:
                text = fh.read()
        except OSError:
            continue
        counter.update(ch for ch in text if 0x3400 <= ord(ch) <= 0x9FFF)
    return counter


def to_ranges(codepoints, gap: int) -> list[tuple[int, int]]:
    """Contiguous runs of `codepoints`, merging runs across gaps of <= `gap`."""
    ranges: list[list[int]] = []
    for cp in sorted(codepoints):
        if ranges and cp - ranges[-1][1] - 1 <= gap:
            ranges[-1][1] = cp
        else:
            ranges.append([cp, cp])
    return [(lo, hi) for lo, hi in ranges]


def complement_ranges(core: list[tuple[int, int]], blocks) -> list[tuple[int, int]]:
    """Codepoints of `blocks` that `core` (sorted, disjoint) does not cover."""
    out: list[tuple[int, int]] = []
    for lo, hi in blocks:
        cur = lo
        for a, b in core:
            if b < cur:
                continue
            if a > hi:
                break
            if a > cur:
                out.append((cur, min(a - 1, hi)))
            cur = max(cur, b + 1)
            if cur > hi:
                break
        if cur <= hi:
            out.append((cur, hi))
    return out


def css_range(lo: int, hi: int) -> str:
    return "U+%04X" % lo if lo == hi else "U+%04X-%04X" % (lo, hi)


def css_unicode_range(ranges: list[tuple[int, int]]) -> str:
    """One `unicode-range` value, wrapped so the generated file stays diffable."""
    parts = [css_range(lo, hi) for lo, hi in ranges]
    lines = []
    for start in range(0, len(parts), 8):
        chunk = ", ".join(parts[start:start + 8])
        lines.append("    " + chunk + ("," if start + 8 < len(parts) else ";"))
    return "\n".join(lines)


def run_subset(src: str, dst: str, *, text_file: str | None, unicodes: str | None,
               layout: str, extra: list[str]) -> float:
    cmd = [sys.executable, "-m", "fontTools.subset", src,
           f"--output-file={dst}", "--flavor=woff2",
           f"--layout-features={layout}", "--name-IDs=*", "--drop-tables+=DSIG"]
    cmd += extra
    if text_file:
        cmd.append("--text-file=" + text_file)
    if unicodes:
        cmd.append("--unicodes=" + unicodes)
    t0 = time.time()
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode != 0:
        raise SystemExit(f"pyftsubset failed for {os.path.basename(dst)}:\n{res.stderr[-1500:]}")
    return time.time() - t0


def subset_chars(src: str, dst: str, chars, layout: str, extra: list[str]) -> float:
    """Subset `src` down to `chars`, through a text file (no shell quoting)."""
    os.makedirs(BUILD_DIR, exist_ok=True)
    text_file = os.path.join(BUILD_DIR, os.path.basename(dst) + ".chars.txt")
    with open(text_file, "w", encoding="utf-8") as fh:
        fh.write("".join(sorted(chars)))
    return run_subset(src, dst, text_file=text_file, unicodes=None, layout=layout, extra=extra)


def misans_charset() -> list[str]:
    return sorted(set(gb2312()) | set(big5_level1()) | set(i18n_corpus())
                  | set(PUNCT) | set(SYMBOLS) | set(LATIN))


def misans_core_charset(carried: set[int]) -> set[int]:
    """Codepoints of the core slice: what the app's own text actually paints.

    Punctuation and every character the UI catalogues use are unconditional —
    the chrome must never fall back to the system face mid-label. The rest of
    the core is the corpus in frequency order, up to MISANS_CORE_COVERAGE of all
    occurrences, so a marker in one code comment cannot drag a rare glyph in.
    """
    counter = app_text_counter()
    total = sum(counter.values()) or 1
    seed = {ord(c) for c in set(PUNCT) | set(SYMBOLS) | set(i18n_corpus()) if ord(c) in carried}
    covered = sum(count for ch, count in counter.items() if ord(ch) in seed)
    for ch, count in counter.most_common():
        cp = ord(ch)
        if cp not in carried or cp in seed:
            continue
        if covered >= total * MISANS_CORE_COVERAGE:
            break
        seed.add(cp)
        covered += count
    return seed


def slice_misans(master: str, *, check: bool) -> list[dict]:
    """Cut `master` into the two MiSans slices and write the @font-face rules."""
    from fontTools.ttLib import TTFont  # imported here: the script also runs --check

    carried = {cp for cp in TTFont(master).getBestCmap()
               if any(lo <= cp <= hi for lo, hi in MISANS_BLOCKS)}
    reachable = sorted(carried)

    core_seed = misans_core_charset(carried)
    core_ranges = to_ranges(core_seed, MISANS_CORE_GAP)
    core = {cp for cp in reachable if any(lo <= cp <= hi for lo, hi in core_ranges)}
    tail = set(reachable) - core
    tail_ranges = complement_ranges(core_ranges, MISANS_BLOCKS)

    slices = [
        ("misans-var-cn-core.woff2", core, core_ranges),
        ("misans-var-cn-tail.woff2", tail, tail_ranges),
    ]
    report = []
    for name, cps, ranges in slices:
        entry = {"file": name, "glyphs": len(cps), "ranges": len(ranges),
                 "bytes": 0, "secs": 0.0, "ranges_spec": ranges}
        if not check:
            dst = os.path.join(OUT_DIR, name)
            entry["secs"] = subset_chars(master, dst, [chr(cp) for cp in cps],
                                         MISANS_LAYOUT_FEATURES, ["--no-hinting"])
            entry["bytes"] = os.path.getsize(dst)
        report.append(entry)

    if not check:
        verify_slices(master, os.path.join(OUT_DIR, slices[0][0]),
                      os.path.join(OUT_DIR, slices[1][0]), carried)
        with open(os.path.join(OUT_DIR, MISANS_SLICES_CSS), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(render_slices_css(report))
    return report


def verify_slices(master: str, core_path: str, tail_path: str, carried: set[int]) -> None:
    """Re-read the two outputs: the partition and the CSS must both be exact."""
    from fontTools.ttLib import TTFont

    core = set(TTFont(core_path).getBestCmap())
    tail = set(TTFont(tail_path).getBestCmap())
    master_cmap = set(TTFont(master).getBestCmap())
    assert not (core & tail), "slices overlap: a character would load both files"
    assert (core | tail) == carried, "slices do not cover the charset the family claims"
    assert carried <= master_cmap, "slices carry a character the master does not"
    for path in (core_path, tail_path):
        font = TTFont(path)
        assert "fvar" in font, f"{os.path.basename(path)} lost the wght axis"


def render_slices_css(report: list[dict]) -> str:
    head = (
        "/* Generated by scripts/build-fonts.py — do not edit by hand.\n"
        " *\n"
        " * MiSans ships as two faces of one family, split by `unicode-range`: the\n"
        " * core slice carries the characters the app's own Chinese text uses, the\n"
        " * tail the rest of the coverage. The ranges below are written from the\n"
        " * generated files, so each character can only ever pull one of them.\n"
        " * Regenerate with the script instead of editing this file.\n"
        " */\n"
    )
    blocks = []
    for entry in report:
        blocks.append(
            "@font-face {\n"
            '  font-family: "MiSans";\n'
            f'  src: url("./{entry["file"]}") format("woff2");\n'
            "  font-weight: 150 700;\n"
            "  font-style: normal;\n"
            "  font-display: swap;\n"
            "  unicode-range:\n"
            f'{css_unicode_range(entry["ranges_spec"])}\n'
            "}\n"
        )
    return head + "\n".join(blocks)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--source-dir", default=DEFAULT_SOURCE)
    ap.add_argument("--check", action="store_true",
                    help="only report what would be produced, write nothing")
    ap.add_argument("--reslice-from", metavar="MASTER.woff2",
                    help="re-cut the MiSans slices from an existing master subset "
                         "instead of rebuilding it from the upstream package")
    args = ap.parse_args()

    os.makedirs(OUT_DIR, exist_ok=True)
    os.makedirs(BUILD_DIR, exist_ok=True)

    if args.reslice_from:
        master = os.path.abspath(args.reslice_from)
        if not os.path.exists(master):
            print("missing master subset:", master)
            return 2
    else:
        need = [INTER_SOURCE, INTER_ITALIC_SOURCE, MISANS_SOURCE]
        missing = [n for n in need if not os.path.exists(os.path.join(args.source_dir, n))]
        if missing:
            print("missing source fonts in", args.source_dir, "->", ", ".join(missing))
            print(__doc__)
            return 2

        charset = misans_charset()
        text_file = os.path.join(BUILD_DIR, "misans-charset.txt")
        with open(text_file, "w", encoding="utf-8") as fh:
            fh.write("".join(charset))
        print(f"MiSans charset: {len(charset)} characters "
              f"(gb2312 6763 + big5-L1 5495 + i18n corpus, union)")

        jobs = [
            ("inter-var-latin.woff2", INTER_SOURCE,
             dict(text_file=None, unicodes=INTER_UNICODES,
                  layout="kern,liga,calt,ccmp,locl,mark,mkmk", extra=[])),
            ("inter-var-italic-latin.woff2", INTER_ITALIC_SOURCE,
             dict(text_file=None, unicodes=INTER_UNICODES,
                  layout="kern,liga,calt,ccmp,locl,mark,mkmk", extra=[])),
        ]

        print(f"\n{'output':32s} {'size':>10s} {'secs':>6s}")
        for name, src, kwargs in jobs:
            dst = os.path.join(OUT_DIR, name)
            src_path = os.path.join(args.source_dir, src)
            if args.check:
                print(f"{name:32s} {'(dry run)':>10s}")
                continue
            secs = run_subset(src_path, dst, **kwargs)
            print(f"{name:32s} {os.path.getsize(dst) / 1024:9.1f}K {secs:6.1f}")

        # The MiSans master is an intermediate: only its two slices ship.
        master = os.path.join(BUILD_DIR, "misans-var-cn.woff2")
        if args.check:
            print(f"{'misans master':32s} {'(dry run)':>10s}")
            return 0
        secs = subset_chars(os.path.join(args.source_dir, MISANS_SOURCE), master,
                            misans_charset(),
                            MISANS_LAYOUT_FEATURES, ["--no-hinting"])
        print(f"{'misans master (intermediate)':32s} {os.path.getsize(master) / 1024:9.1f}K {secs:6.1f}")

        lic = os.path.join(args.source_dir, "LICENSE.txt")
        if os.path.exists(lic):
            dst = os.path.join(OUT_DIR, "Inter-LICENSE.txt")
            with open(lic, encoding="utf-8") as fh_in, open(dst, "w", encoding="utf-8", newline="\n") as fh_out:
                fh_out.write(fh_in.read())
            print(f"{'Inter-LICENSE.txt':32s} {os.path.getsize(dst) / 1024:9.1f}K")

    report = slice_misans(master, check=args.check)
    total = sum(entry["bytes"] for entry in report)
    print(f"\n{'MiSans slice':32s} {'glyphs':>7s} {'size':>10s} {'ranges':>7s} {'secs':>6s}")
    for entry in report:
        size = "(dry run)" if args.check else f"{entry['bytes'] / 1024:9.1f}K"
        print(f"{entry['file']:32s} {entry['glyphs']:7d} {size:>10s} {entry['ranges']:7d} "
              f"{entry['secs']:6.1f}")
    if not args.check:
        print(f"{'total':32s} {'':7s} {total / 1024:9.1f}K "
              f"(one file was {os.path.getsize(master) / 1024:.1f}K)")
        print(f"{MISANS_SLICES_CSS:32s} {os.path.getsize(os.path.join(OUT_DIR, MISANS_SLICES_CSS)) / 1024:9.1f}K")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
