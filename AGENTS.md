# Rabbit Chat Studio — Tauri 2.0 (Rust + React)

Desktop AI chat client (Tauri 2 + React 19 + TS + Vite, Rust backend) that talks to any OpenAI-compatible API and adds **Skills**, **Tools**, and **Sub-Agents**.

**This file is the index.** The reference material lives in `docs/` — five
topic files under `docs/agents/` plus the visual spec in `docs/agents/interface-design.md`; open
the matching one before the work it governs, not after. Everything in them is
normative — the split is by topic, not by importance.

## Docs map

| Read this | Before you… | It holds |
|---|---|---|
| [`docs/agents/interface-design.md`](docs/agents/interface-design.md) | change anything the user draws | the mandatory `docs/agents/interface-design.md` contract and its non-negotiables: tokens only, one accent, no elevation, 4px radius, one motion curve, hairlines, the shared primitives, the 34px compact zone, sentence case, and the theme × palette × glass check matrix |
| [`docs/agents/tech-stack.md`](docs/agents/tech-stack.md) | build, check or test anything | dev / build / verify / test commands, per-crate `cargo test -p …`, version sync, and the Cargo mirror override for restricted networks |
| [`docs/agents/architecture.md`](docs/agents/architecture.md) | need the shape of the system | the frontend ↔ Rust split and the message path, the plugin bus (LLM → tool → bus → instance × N), services and the manager window, every runtime file (`%APPDATA%`, `.data`, sqlite), the sub-agent prompt files (`llm/`), and the Tauri 2 specifics of this repo |
| [`docs/agents/domain_extern_instruction.md`](docs/agents/domain_extern_instruction.md) | add a module for a specific industry (a viewer for its files, a flow that reads and edits them) | the decision table (plugin / skill / script / generic figure / domain module), why the code goes in `src/domains/<name>/` with a same-named `api` / `types` / `ipc` trio rather than an `app/{ui,backend}` split, the dependency rules, the four shared edit points, the run-directory layout with `manifest.json`, and the select → reference → propose → confirm edit loop |
| [`docs/agents/modules.md`](docs/agents/modules.md) | touch a feature and need its files | `src/` and `src-tauri/src/` file by file: which file owns which concern, plus pointers to the policy pages |
| [`docs/agents/turn-policy.md`](docs/agents/turn-policy.md) | change the tools, the turn loop, the composer attachments or voice | the skills path-isolation rule, the tool family and dangerous commands, turn guards (rounds / tool calls / repeated failures), parallel tool calls, turn identity (Stop, superseded turns, resumed plans), composer attachments (`@` files, paste / drop, PDF mentions), the voice humanization switch |
| [`docs/agents/workflow.md`](docs/agents/workflow.md) | ship, publish or debug a trap | the release pipeline and its git-tag rule, Microsoft Store (MSIX), the GitHub Pages site (including `docs/site/assets/site.css`, which mirrors the tokens), and the gotcha list |
| [`docs/agents/interface-design.md`](docs/agents/interface-design.md) | make any visual decision | colours, typography, spacing, components, motion, both themes — the single source of truth |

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
- **`CHANGELOG.md` is generated, not written.** `scripts/gen-changelog.cjs`
  renders the commits between two tags; put the information in the commit
  message (English subject, Chinese body) and never hand-edit the file.
  `--write` keeps the newest 20 version sections (`KEEP_VERSIONS`, or
  `--keep <n>`): older ones are cut from the file, and the full history stays
  on the GitHub Releases page, which every section already links to.

## Change log

Newest first. One line per change that moved code between modules or changed a
layering rule; feature work keeps its own line in the topic file it belongs to.

| Date | Change | Modules | Why |
|---|---|---|---|
| 2026-12-10 | Plugin bridge: three native window verbs `ui.open_session` / `ui.open_panel` / `ui.toast` (`plugins/bridge/ui.rs`, level Write, category `ui`): each checks its arguments and emits one `plugin-ui` event whose payload is the `PluginUiCommand` enum (`events.rs`); the main window runs it in `src/uiBridge.ts` (`runPluginUi`, one switch, unknown panel/verb → `ignored`) through the existing notification-card open path, `setSidebar` and `setError`. `ChatNoticeTone` gained `info` (accent colour) so a plugin's "message sent" is not a warning bar. Live view: a `turn-state`(`running`) for the visible conversation now calls `ensureDriverFor` at once instead of waiting for the 30 s reconcile, so a plugin's `chat.send` turn streams in the window like a background turn | `plugins/bridge/{ui,policy,mod}.rs`, `events.rs`, `src/uiBridge.ts`, `src/uiBridge.test.ts`, `src/api/app.ts`, `App.tsx`, `components/ChatNotice.tsx`, `App.css` | The bridge could open windows and change the backdrop but could not bring a conversation forward or say anything in the one the user is looking at; and a plugin-initiated turn showed a silent badge for up to 30 s while the window displayed that very conversation. Verification: `cargo check` clean, `cargo test --lib plugins::bridge` 33 passed, `tsc` clean, `vitest run src/uiBridge.test.ts` 5 passed |
| 2026-12-10 | Plugin bridge: `chat-token` / `chat-done` / `chat-error` / `chat-retry` carry `session_id` (omitted when unknown); `ipc.status` and the new read-only command `list_ipc_capabilities` expose the method table with `Category` (bridge / chat / turn / workspace / ui / config / other) and `level`; the manager panel's IPC editor draws it as grouped checkboxes (`src/components/PluginCapabilities.tsx`, the textarea stays the source of truth) and the import notice lists what the imported plugin's manifest can reach (turns highlighted). | `events.rs`, `plugins/bridge/{policy,mod}.rs`, `ipc/plugins_config.rs`, `PluginManagerPanel.tsx` | The policy was a free-text list the user could not read against a table, and imported manifests could enable a wide policy without the user ever seeing it. |
| 2026-12-10 | Toolbar: the History button shows a `toolbar-btn-count` with the number of conversations whose turn is running (`runningSessions`, current one included), hidden at 0; the existing `--waiting` badge for other sessions awaiting the user is unchanged | `src/App.tsx` | The History button only advertised sessions awaiting input, so a running background conversation was invisible while the sidebar was closed; `runningSessions` is the same source the History panel's running badges read, so the two agree |
| 2026-12-10 | Frontend: `ChatMessage.tsx` (2194 lines) → 1267 lines; its React-free half moved to `utils/messageMarkdown.ts` (markdown-it instance, plain-text / system-note / attachment views), `utils/messageHighlights.ts` (`@file`, path, skill and agent mention highlighting, local-image hydration) and `utils/messageStream.ts` (`useStreamedText`, writing indicator). `SettingsPanel.tsx` (2078 lines) → 1894 lines; its option tables and config helpers moved to `utils/settingsTheme.ts` and `utils/settingsModels.ts`. Both panels keep their named exports; `App.tsx` imports them lazily and is unchanged | `src/components/{ChatMessage,SettingsPanel}.tsx`, `src/utils/`, `src/settingsModels.test.ts` | Decoupling: the panels hold only JSX and state; the rules that decide what a reply *is* are plain functions with no React import. Deliberately **not** done: the 8 `<section>`s inside `SettingsPanel` stay in the component — they read and write the same 26 `useState`s, and splitting them would mean passing dozens of props, which adds coupling rather than removing it. Verification: `tsc` and `vite build` clean; `vitest` 108 passed (93 existing + 15 new for `settingsModels`). Two limits, stated rather than glossed over: (1) neither panel was viewed in a running Tauri window — the panels need the Tauri runtime and cannot mount in a plain browser; the new modules were confirmed to load through the dev server and (for `ChatMessage`) 11 of 12 output fields were byte-identical against the `HEAD` helpers on a fixed sample. (2) KaTeX rendering and path highlighting need a DOM / Tauri `stat` and are not covered by any test in this repo (vitest runs `environment: "node"`); `messageHighlights.ts` has no unit test. Process note: the first `SettingsPanel` split reported in the previous session was found **not on disk** at the start of this one (file identical to `HEAD`); it was redone here and verified |
| 2026-12-10 | Backend: `mcp.rs` (2973 lines) split into `mcp/{mod,types,config,stdio,http,tools}.rs` (largest 719 lines); `plugins/bridge.rs` (2016 lines) split into `plugins/bridge/{mod,policy,args,chat}.rs` next to the existing `catalog.rs` (largest 549 lines). `mcp::` and `bridge::` stay flat namespaces through `pub use` re-exports, so no caller outside the two directories changed. Items a sibling file needs are `pub(super)`, which is the visibility they had as private items of one file | `src-tauri/src/mcp/`, `src-tauri/src/plugins/bridge/` | Decoupling: transport code (stdio process pool, SSE, streamable HTTP) no longer shares a file with the registry and the Tauri commands; the bridge's `chat_*` verbs, the `plugin.json` policy and the `Bridge` state are separate. Verification: `cargo check` and the test build are clean (0 warnings); `cargo test --lib` 887 passed, the same 4 pre-existing failures as `HEAD` (one of the four, `tools::serve`, was fixed in `6a17d5a`). Integrity: every top-level item of the two original files was matched against the new directories (0 missing). One slip during the split is worth knowing: the first cut of `mcp.rs` dropped lines 1298–1436 (the stdio JSON-RPC helpers and `stdio_init`) into no file; the compiler caught it and the block was restored from `HEAD` verbatim before verification |
| 2026-12-10 | Backend: `tools/memory.rs` (6927 lines) split into `tools/memory/{mod,entry,load,hint,write,consolidate,sweep,handler,panel}.rs` (largest file 2343 lines); `lib.rs` (3568 lines) split into `config.rs` (the `AppConfig` / `ModelSettings` / `SecurityConfig` / `VoiceConfig` data model and the tool-id constants), `state.rs` (`AppState`, `ConfirmState`, gate types) and `window.rs` (single-instance probe, window backdrop, `create_main_window`), leaving `lib.rs` at 2024 lines. `mod.rs` keeps one flat `tools::memory::` namespace and `lib.rs` re-exports every moved item under its original `crate::X` name, so no caller outside the four files changed. Each moved test block moved with the code it tests | `src-tauri/src/{lib,config,state,window}.rs`, `src-tauri/src/tools/memory/` | Decoupling: `lib.rs` no longer mixes the data model, runtime state, window plumbing and the `run()` wiring. Verification: `cargo check` clean (0 warnings); `cargo test --lib` 887 passed. **4 tests fail and also fail on `HEAD` before this change** (`plugins::package::tests::export_packs_payload_and_strips_secrets`, `tools::file_locks::tests::read_recorded_under_a_verbatim_path_is_found_by_its_plain_spelling`, `tools::tests::resolve_safe_path_allows_new_file_inside_workspace`, `tools::serve::tests::shutdown_all_verifies_running_trees`); they are in modules this change did not touch and are left as they were. Of the four, `tools::serve::tests::shutdown_all_verifies_running_trees` has since been fixed in `6a17d5a`: on macOS a zombie pid now counts as exited, so the turn-end shutdown no longer spins the 3 s verify deadline and no longer logs a false `exit NOT confirmed` |
| 2026-12-10 | Removed the Traditional-Chinese bundle: `src/i18n/messages/zh-TW.ts` deleted (1432 lines); `Locale` / `Language` are `en` \| `zh-CN`; OS detection maps every Chinese tag to `zh-CN` (frontend and `system_locale.rs`). A persisted `zh-TW` (config or localStorage) is coerced to `zh-CN` by `normalizeLocale()`, and `system_locale::is_supported` still accepts it so the choice is not re-claimed | `src/i18n/`, `src/types/config.ts`, `src/start-screen-gallery.tsx`, `src/plugin-manager.tsx`, `src/App.tsx`, `src-tauri/src/system_locale.rs` | No Traditional-Chinese users; one fewer copy of ~1400 message lines to keep in sync. Existing `zh-TW` users keep a Chinese UI instead of falling back to English |
| 2026-12-10 | Frontend: `api.ts` (2051 lines) split into `src/api/{config,workspace,chat,history,skills,evolution,app,tools,mcp,plugins,agents}.ts`, `types.ts` (1850 lines) into `src/types/{chat,tools,config,security,update,models,workspace,skills,evolution,mcp,plugins,agents}.ts`; both originals are `export *` barrels so every `from "./api"` / `from "./types"` import is unchanged | `src/api.ts`, `src/api/`, `src/types.ts`, `src/types/` | One frontend file per backend `src-tauri/src/ipc/` domain; adding a command means touching the matching pair, not two 2000-line files |
| 2026-12-10 | Frontend: boot-veil lifecycle moved to `src/hooks/useStartupVeil.ts`; the three mention popups (`@` files, `/` skills, `+` agents) share one `useMentionPopup<T>` state machine in `src/hooks/useMentionPopup.ts`; the pure DOM theme/glass/vignette helpers moved to `src/utils/theme.ts`. `App.tsx` 7847 → 7445 lines, no behaviour change | `src/App.tsx`, `src/hooks/`, `src/utils/theme.ts` | Decoupling: `App()` keeps only the send pipeline; a new mention source is one hook call instead of four `useState`s. `pendingAutoPrompts` deliberately stays in `App` — its flush effect is the send pipeline itself (`sendMessage`, `startBackgroundTurn`, `driversVersion`) |
| 2026-12-10 | `util::walk_files` replaces `experience.rs`'s private walk; `db::delete_history` takes an `after_rows_deleted` callback and `ipc/history.rs` supplies the timer cancellation | `util.rs`, `experience.rs`, `db/history.rs`, `ipc/history.rs` | Decoupling: the data layer no longer imports `tools::timer`; one shared depth-limited walk instead of per-module recursion |

## Keeping the split honest

- New material goes into the file that owns the topic, then gets **one line in
  the table above** — the map is the only list of files, so it cannot drift out
  of sync.
- Keep this index an index. It answers "where do I read?" and "what applies
  everywhere"; it is not the place for a new section that belongs in a
  `docs/agents/` file.
- `docs/wiki/{en,zh}/development-and-architecture.md` shows the repo tree to
  users — add a line there when the top level of the repository changes.
