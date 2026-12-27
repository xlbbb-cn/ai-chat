# Tech stack, commands and toolchain

> Part of the Rabbit Chat Studio developer docs. Read this when you need to build, check or test something.
> The index for all of them is [`AGENTS.md`](../../AGENTS.md) — it also holds
> the rules that apply to every change, whatever file you ended up in.

## Commands

```sh
# Dev (hot-reload). Runs `npm run dev` (Vite on :1420) then launches Tauri.
npm run tauri dev

# Frontend only (Vite on :1420, strictPort — must be free)
npm run dev

# Production build. NOTE: this runs `sync-version:git-tag` first, so the
# repo must have a git tag (e.g. v1.1.1) or the build aborts.
npm run tauri build

# Type-checks
npx tsc --noEmit                                  # frontend
cargo check --manifest-path src-tauri/Cargo.toml  # rust

# Version sync (package.json ↔ Cargo.toml ↔ tauri.conf.json)
node scripts/sync-version.cjs --from-git-tag
node scripts/sync-version.cjs --bump patch
npm run sync-version:git-tag
npm run sync-version:bump-patch

# Rust unit tests (inside the `tools` module: dispatcher, `tools/todos`, `tools/timer`)
cargo test --manifest-path src-tauri/Cargo.toml

# Standalone library crates under `src-tauri/src/utils/` are workspace members,
# so the app crate's `cargo test` skips them — target them by package name.
cargo test --manifest-path src-tauri/Cargo.toml -p knowledge-graph
cargo test --manifest-path src-tauri/Cargo.toml -p pdf2md-rs
```

### Cargo mirror (CN / restricted networks)

`~/.cargo/config` may point at the USTC git registry, which can be unreachable. If `cargo` fails to fetch deps, override the source:

```sh
cargo check --manifest-path src-tauri/Cargo.toml \
  --config 'source.crates-io.replace-with="rsproxy-sparse"' \
  --config 'source.rsproxy-sparse.registry="sparse+https://rsproxy.cn/index/"'
```

### Local voice runtime (shared Python env for ASR + TTS)

Local voice features do **not** link the Rust `sherpa-onnx` crate any more
(no 130 MB archive / 900 MB static `onnxruntime.lib` at Rust build time).
Only `cpal` stays in Rust for microphone capture; inference runs in
separate persistent Python child processes on the shared `py313` venv
under `APP_RUN_ENV` (`<app_data>/env`):

- ASR (`src-tauri/src/asr/`): `sherpa-onnx==2.0.4` Python package running
  SenseVoice-Small int8 + Silero VAD. Models stay in `<app_data>/env/asr/`
  (~230 MB, downloaded on demand from `hf-mirror.com` / HuggingFace).
- TTS (`src-tauri/src/tts/`): MOSS-TTS-Nano ONNX CPU via upstream
  `OrtCpuRuntime` (`ort_cpu_runtime.py`, vendored Apache-2.0) — only
  `onnxruntime`, `numpy` and `sentencepiece` are imported (no PyTorch).
  Weights (16 files, 763 191 513 B ≈ 728 MiB) download on demand into
  `<app_data>/env/tts-models/` from `hf-mirror.com` then `huggingface.co`.
- `speech_env.rs` deterministically prepares `py313` (`uv` from PATH or
  its PyPI wheel) and runs `uv pip install sherpa-onnx==2.0.4 onnxruntime
  numpy sentencepiece` (PyPI first, Tsinghua mirror fallback) before
  either engine starts. Both workers speak length-prefixed binary frames
  (`speech_ipc.rs`) over stdin/stdout and are spawned with `-B` and
  `PYTHONUTF8=1`.

### Bundled webfonts (Inter + MiSans)

`src/assets/fonts/` holds four subset `woff2` files — Inter's Latin subset
(upright + italic) and MiSans' variable Chinese subset in two `unicode-range`
slices (core + tail). They are **generated**, not hand-edited:
`scripts/build-fonts.py` derives them from the upstream packages and prints the
resulting sizes, and it writes the MiSans `@font-face` rules into
`misans-slices.css` (imported at the top of `src/App.css`) so the ranges can
never drift from the files. Every rule asks for the `--font-sans` /
`--font-mono` token (see the Typography section of [`interface-design.md`](interface-design.md)).

```sh
# One-time: the subsetter needs fontTools + Brotli (in the project venv).
uv pip install fonttools brotli

# Sources are not in the repo (~260 MB together). Download, then extract the
# three files this script reads into .data/tmp/fonts/:
#   Inter 4.1  https://rsms.me/inter/download/          -> web/InterVariable.woff2,
#                                                          web/InterVariable-Italic.woff2, LICENSE.txt
#   MiSans     https://hyperos.mi.com/font/zh/download/ -> 可变字体/MiSansVF.ttf
python scripts/build-fonts.py                       # writes src/assets/fonts/
python scripts/build-fonts.py --check               # report only, write nothing

# Re-cut the MiSans slices from an already built master subset — neither the
# 260 MB download nor a full re-subset. The master is an intermediate and is
# not committed; restore the pre-split file from git if you need it:
#   git log --diff-filter=D --oneline -- src/assets/fonts/misans-var-cn.woff2
python scripts/build-fonts.py --reslice-from <master.woff2>
```

Expected output (the numbers a review checks against):

| file | size | coverage |
|---|---|---|
| `inter-var-latin.woff2` | ~68 KB | Latin-1 + Ext-A + punctuation, `wght` 100–900, `opsz` 14–32 |
| `inter-var-italic-latin.woff2` | ~74 KB | the same, italic |
| `misans-var-cn-core.woff2` | ~716 KB | the 99% of the app's own Chinese text (i18n ∪ docs ∪ comments) + punctuation and symbol blocks, 2 320 glyphs |
| `misans-var-cn-tail.woff2` | ~2.8 MB | the rest of GB2312 ∪ Big5 level 1 — the i18n catalogues' own CJK is in core |
| `misans-slices.css` | ~13 KB | generated `@font-face` rules for both slices, `unicode-range` written from the files |

That coverage is deliberately finite: a character outside it renders in the
system CJK stack (Segoe UI / 微软雅黑 / 苹方) instead of a tofu box, which is why
the `--font-sans` token keeps those families. Widen the coverage in the script
rather than patching a `woff2` by hand.

Licensing: Inter is SIL OFL 1.1 (`src/assets/fonts/Inter-LICENSE.txt`); MiSans is
Xiaomi's own free-for-commercial-use licence, which **requires a visible credit
in the software** (the Fonts row in Settings → About) and forbids adapting the
font. Read `src/assets/fonts/MiSans-NOTICE.txt` before changing how the subset is
produced or what credit the app shows.
