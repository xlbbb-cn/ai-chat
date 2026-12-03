"""@description: Rebuild the bundled UI webfonts (Inter latin + MiSans CJK) from the upstream packages.
@usage: python scripts/build-fonts.py [--source-dir .data/tmp/fonts] [--check]

The app ships three subset woff2 files in src/assets/fonts:

  inter-var-latin.woff2         Inter 4.1 variable, latin subset (wght 100-900, opsz 14-32)
  inter-var-italic-latin.woff2  the same for italics
  misans-var-cn.woff2           MiSans variable (wght 150-700), Chinese subset

Chinese coverage is GB2312 (6763) + Big5 level 1 (5495) + every CJK/fullwidth
character the app's own i18n catalogues contain, so the three shipped locales
render from MiSans. Anything outside that set falls through to the system CJK
stack (see --font-sans in src/App.css) rather than showing a tofu box.

Sources (not in the repo, ~260 MB together):
  Inter 4.1  https://rsms.me/inter/download/  -> web/InterVariable.woff2, web/InterVariable-Italic.woff2, LICENSE.txt
  MiSans     https://hyperos.mi.com/font/zh/download/  -> 可变字体/MiSansVF.ttf

Extract the three files into .data/tmp/fonts/ then run this script:

  unzip Inter-4.1.zip 'web/InterVariable*.woff2' 'LICENSE.txt'
  unzip MiSans.zip '可变字体/MiSansVF.ttf'

Requires fontTools + brotli:  uv pip install fonttools brotli
"""

from __future__ import annotations

import argparse
import glob
import os
import subprocess
import sys
import time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
DEFAULT_SOURCE = os.path.join(ROOT, ".data", "tmp", "fonts")
OUT_DIR = os.path.join(ROOT, "src", "assets", "fonts")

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


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--source-dir", default=DEFAULT_SOURCE)
    ap.add_argument("--check", action="store_true",
                    help="only report what would be produced, write nothing")
    args = ap.parse_args()

    need = [INTER_SOURCE, INTER_ITALIC_SOURCE, MISANS_SOURCE]
    missing = [n for n in need if not os.path.exists(os.path.join(args.source_dir, n))]
    if missing:
        print("missing source fonts in", args.source_dir, "->", ", ".join(missing))
        print(__doc__)
        return 2

    os.makedirs(OUT_DIR, exist_ok=True)
    tmp_dir = os.path.join(ROOT, ".data", "tmp", "font-build")
    os.makedirs(tmp_dir, exist_ok=True)

    cjk = sorted(set(gb2312()) | set(big5_level1()) | set(i18n_corpus())
                 | set(PUNCT) | set(SYMBOLS) | set(LATIN))
    charset = os.path.join(tmp_dir, "misans-charset.txt")
    with open(charset, "w", encoding="utf-8") as fh:
        fh.write("".join(cjk))
    print(f"MiSans charset: {len(cjk)} characters "
          f"(gb2312 6763 + big5-L1 5495 + i18n corpus, union)")

    jobs = [
        ("inter-var-latin.woff2", INTER_SOURCE,
         dict(text_file=None, unicodes=INTER_UNICODES,
              layout="kern,liga,calt,ccmp,locl,mark,mkmk", extra=[])),
        ("inter-var-italic-latin.woff2", INTER_ITALIC_SOURCE,
         dict(text_file=None, unicodes=INTER_UNICODES,
              layout="kern,liga,calt,ccmp,locl,mark,mkmk", extra=[])),
        ("misans-var-cn.woff2", MISANS_SOURCE,
         dict(text_file=charset, unicodes=None,
              layout="kern,liga,calt,ccmp,locl,mark,mkmk", extra=["--no-hinting"])),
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

    lic = os.path.join(args.source_dir, "LICENSE.txt")
    if os.path.exists(lic) and not args.check:
        dst = os.path.join(OUT_DIR, "Inter-LICENSE.txt")
        with open(lic, encoding="utf-8") as fh_in, open(dst, "w", encoding="utf-8", newline="\n") as fh_out:
            fh_out.write(fh_in.read())
        print(f"{'Inter-LICENSE.txt':32s} {os.path.getsize(dst) / 1024:9.1f}K")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
