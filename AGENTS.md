# Rabbit Chat Studio — Tauri 2.0 (Rust + React)

Desktop AI chat client (Tauri 2 + React 19 + TS + Vite, Rust backend) that talks to any OpenAI-compatible API and adds **Skills**, **Tools**, and **Sub-Agents**.

**This file is the index.** The reference material lives in `docs/` — the topic
files under `docs/agents/`, plus the visual spec in
`docs/agents/interface-design.md` and the change log in
`docs/agents/change-log.md`; open the matching one before the work it governs,
not after. Everything in the topic files is normative — the split is by topic,
not by importance.

## Docs map

| Read this | Before you… | It holds |
|---|---|---|
| [`docs/agents/interface-design.md`](docs/agents/interface-design.md) | change anything the user draws | the mandatory `docs/agents/interface-design.md` contract and its non-negotiables: tokens only, one accent, no elevation, 4px radius, one motion curve, hairlines, the shared primitives, the 34px compact zone, sentence case, and the theme × palette × glass check matrix |
| [`docs/agents/tech-stack.md`](docs/agents/tech-stack.md) | build, check or test anything | dev / build / verify / test commands, per-crate `cargo test -p …`, version sync, and the Cargo mirror override for restricted networks |
| [`docs/agents/architecture.md`](docs/agents/architecture.md) | need the shape of the system | the frontend ↔ Rust split and the message path, the plugin bus (LLM → tool → bus → instance × N), services and the manager window, every runtime file (`%APPDATA%`, `.data`, sqlite), the sub-agent prompt files (`llm/`), and the Tauri 2 specifics of this repo |
| [`docs/agents/domain_extern_instruction.md`](docs/agents/domain_extern_instruction.md) | add a module for a specific industry (a viewer for its files, a flow that reads and edits them) | the decision table (plugin / skill / script / generic figure / domain module), why the code goes in `src/domains/<name>/` with a same-named `api` / `types` / `ipc` trio rather than an `app/{ui,backend}` split, the dependency rules, the four shared edit points, the run-directory layout with `manifest.json`, and the select → reference → propose → confirm edit loop |
| [`docs/agents/modules.md`](docs/agents/modules.md) | touch a feature and need its files | `src/` and `src-tauri/src/` file by file: which file owns which concern, plus pointers to the policy pages |
| [`docs/agents/turn-policy.md`](docs/agents/turn-policy.md) | change the tools, the turn loop, the composer attachments or voice | the skills path-isolation rule, the tool family and dangerous commands, plan mode (per-conversation read-only tool set, `plan` tool, `todos ask` clarification, the refusal table, the scratch-script exception, the plan review loop), turn guards (rounds / tool calls / repeated failures), parallel tool calls, turn identity (Stop, superseded turns, resumed plans), composer attachments (`@` files, paste / drop, PDF mentions), the voice humanization switch |
| [`docs/agents/workflow.md`](docs/agents/workflow.md) | ship, publish or debug a trap | the release pipeline and its git-tag rule, Microsoft Store (MSIX), the GitHub Pages site (including `docs/site/assets/site.css`, which mirrors the tokens), and the gotcha list |
| [`docs/agents/interface-design.md`](docs/agents/interface-design.md) | make any visual decision | colours, typography, spacing, components, motion, both themes — the single source of truth |
| [`docs/agents/change-log.md`](docs/agents/change-log.md) | record a move between modules, or ask why one happened | the append-only log — newest first, one row per change that crossed a module boundary or changed a layering rule (date · change · modules · why) |

`docs/agents/` and `docs/agents/interface-design.md` are developer documentation; only
`docs/site/` is published to Pages (`.github/workflows/pages.yml`).

## Always true

These apply to every change, so they stay here instead of hiding in a file you
might not open.

- **The interface follows [`docs/agents/interface-design.md`](docs/agents/interface-design.md).** Tokens only — a literal hex,
  or a literal `blur(20px)` / `saturate(180%)`, outside the token blocks in
  `src/App.css` is a bug; when a value has no token, add the token, do not
  hardcode it at the call site. One accent colour, no elevation, 4px radii, one
  motion curve. Check light **and** dark, `data-palette`
  (`default`/`cream`/`macaron`) and `data-glass` (`off`/`subtle`/`standard`/`strong`),
  plus the vibrancy frame (Windows Acrylic, the macOS `NSVisualEffectView`
  sheet). Details:
  [`docs/agents/interface-design.md`](docs/agents/interface-design.md).
- **Verify with `npx tsc --noEmit && npx vite build`.** Never `npm run build`
  for verification: it runs `sync-version:git-tag` first and aborts without a
  git tag. When Rust moved, add
  `cargo check --manifest-path src-tauri/Cargo.toml`, and use
  `cargo test --manifest-path src-tauri/Cargo.toml -p <crate>` for the
  standalone crates ([`tech-stack.md`](docs/agents/tech-stack.md)).
- **A skill never leaves its own directory.** Every path a skill touches is
  relative to the folder holding its `SKILL.md`, unless the user named an
  absolute path. Do not add code that lets a skill escape that root.
- **Plan mode is read-only by contract.** While `config.plan_mode` is on
  (per-conversation, `session_meta.plan_mode`) the payload is the fixed
  read-only set plus the `plan` tool (`plan::plan_mode_tools`, plus a narrowed
  `run_shell` and a `file_actions` `write` confined to the session's script
  folder) and every dispatched call passes `plan::refusal` (`run_tool_call` +
  `execute_tool`). A new tool is a write unless it is explicitly on that
  allowlist, and the only writes plan mode allows are the session's plan file
  through `plan` and scratch scripts inside `.data/tmp/plan/<session_id>/`
  (written with `file_actions write`, run by one direct `run_shell` call of a
  script in that folder). Details:
  [`docs/agents/turn-policy.md`](docs/agents/turn-policy.md) → Plan mode.
- **The composer's `/` picker is the one capability list** — built-in commands
  (`tool`), workspace skills (`skill`) and embeddable sub-agents (`agent`)
  ranked together and each row labelled with its kind
  (`src/composerCapabilities.ts`); the old `+` popup merged into it. Details:
  [`docs/agents/interface-design.md`](docs/agents/interface-design.md) →
  Composer mention popups.
- **Built-in features are triggered by built-in slash commands.** A built-in
  command is `/name` typed as the whole draft (or picked from the `/` popup)
  and is never sent as a message; commands are the `tool` rows ahead of the
  workspace skills and **shadow a skill of the same name**
  (`src/slashCommands.ts`). There is no composer button for them — `/plan` and
  `/research` are the first two, with the active mode stated in the composer's
  status bar. Details:
  [`docs/agents/turn-policy.md`](docs/agents/turn-policy.md) → Built-in slash
  commands.
- **Research mode is not read-only.** While `config.research_mode` is on
  (per-conversation, `session_meta.research_mode`) the normal tool selection
  stays and the `research` tool is added; the model writes the whole report
  file `.data/research/<session_id>.md` with it, and the report overlay
  (`ResearchReportModal`) reads it back through `get_research`. Details:
  [`docs/agents/turn-policy.md`](docs/agents/turn-policy.md) → Research mode.
- **`CHANGELOG.md` is generated, not written.** `scripts/gen-changelog.cjs`
  renders the commits between two tags; put the information in the commit
  message (English subject, Chinese body) and never hand-edit the file.
  `--write` keeps the newest 20 version sections (`KEEP_VERSIONS`, or
  `--keep <n>`): older ones are cut from the file, and the full history stays
  on the GitHub Releases page, which every section already links to.

## Change log

Newest first. One line per change that moved code between modules or changed a
layering rule; feature work keeps its own line in the topic file it belongs to.
The table lives in [`docs/agents/change-log.md`](docs/agents/change-log.md) —
put a new row at its top, not here.

## Keeping the split honest

- New material goes into the file that owns the topic, then gets **one row at
  the top of [`docs/agents/change-log.md`](docs/agents/change-log.md)** and, when
  it is a new file, **one line in the map above** — the map is the only list of
  files, so it cannot drift out of sync.
- Keep this index an index. It answers "where do I read?" and "what applies
  everywhere"; it is not the place for a new section that belongs in a
  `docs/agents/` file.
- `docs/wiki/{en,zh}/development-and-architecture.md` shows the repo tree to
  users — add a line there when the top level of the repository changes.
