# Modules — project layout

> Part of the Rabbit Chat Studio developer docs. Read this when you are looking
> for the files of a feature. It is an index: what each file holds and where a
> concern lives. The rules that govern tools, turn guards, attachments and voice
> are in [`turn-policy.md`](turn-policy.md); the index for all of them is
> [`AGENTS.md`](../../AGENTS.md) — it also holds the rules that apply to every
> change, whatever file you ended up in.

## Project layout

```
src/                       # React 19 + TS frontend
  App.tsx                  # main UI shell
  api.ts                   # `export *` barrel over api/ (invoke/listen wrappers)
  api/                     # one file per `src-tauri/src/ipc/` domain
  api/events.ts            # `listen()` over the backend `app-event-batch` frame envelope
                           #   (single native subscription, FIFO dispatch, per-callback
                           #   try/catch; `notify.tsx` keeps native Tauri `listen`)
  types.ts                 # `export *` barrel over types/
  types/                   # shared TS types, split by the same domains
  hooks/                   # `useStartupVeil`, `useMentionPopup`, `useRabbitIdle` (the
                           # empty-state face's pointer glance, random looks and the
                           # triggered smile; see docs/agents/change-log.md)
  utils/rabbitIdle.ts      # the idle face's action table — what `useRabbitIdle` plays and
                           # the menu bar icon mirrors (`TrayAction`): four equal-weight
                           # looks (left/right/up/down — the smile is never rolled, it
                           # answers a moment), the cadence gap, the look clamp, the hold
                           # times. Pure, tested in `rabbitIdle.test.ts`
  utils/theme.ts           # DOM-only theme / glass / vibrancy helpers used by App
  utils/voiceDictation.ts  # voice capsule loop reducer (listening / paused / thinking /
                           #   responding), silence watcher, barge-in helpers (`inject-input`
                           #   adds to the running turn; `external-turn` adopts a stream
                           #   started outside the capsule);
                           #   `isModelInitializing` status-line gate for `asr-state`
                           #   model loading; `micOff` / `mic-toggle` mic switch across
                           #   phases; DOM-free, tested in `src/voiceDictation.test.ts`
  utils/shortcut.ts        # capsule shortcut chord parse/format/match and key-event
                           #   capture (the configurable mic toggle); pure, tested in
                           #   `src/utils/shortcut.test.ts`
  utils/messageMarkdown.ts # markdown-it instance and the text-only views of a
                           # reply (plain text, system notes, attachments) — the
                           # React-free half of ChatMessage.tsx; its image rule
                           # is where a picture becomes a focusable open target
                           # and its link rule renders only the destinations
                           # `messageLink.ts` accepts (no `href`, `data-link-*`)
  utils/messageLink.ts     # a reply's markdown link (`[text](http(s)…)` /
                           # `file:…`): accepted destinations, the open /
                           # reveal fallback, and the DOM -> link readback;
                           # pure rules, tested in messageLink.test.ts
  utils/planEditorMarkdown.ts # the plan editor's markdown-it instance: no
                           # highlight.js / KaTeX, breaks: false (source-faithful);
                           # link / autolink / image render, destinations stay in
                           # data-link-href / data-plan-image-src (never an href)
  utils/htmlToMarkdown.ts  # plan editor DOM -> Markdown: the `MdNode` mirror
                           # + pure `renderMdBlock` / `serializePlanBlocks`
                           # (untouched blocks keep their source bytes) + the
                           # DOM adapter; tests in planRichText.test.ts
  utils/planDiff.ts        # plan review diff vs the previous revision: block LCS
                           # + token-level `inlineDiff` (pure, planDiff.test.ts)
  utils/planDiffMarks.ts   # paint the diff on the editor DOM (`plan-rt-add` /
                           # `plan-rt-del` / ghost blocks), clear it, and
                           # `normalizeBlockHtml` for the serializer's compare
  utils/planMermaid.ts     # mermaid block in the plan editor: augment a
                           # `pre > code.language-mermaid` block (data-plan-mermaid,
                           # data-mode diagram|source, view child, 源码/预览 toggle),
                           # draw via mermaidDiagrams.renderMermaidSvg, theme redraw
  utils/planEditorImages.ts # hydrate a workspace image placeholder in the plan
                           # editor (chat cache + readWorkspaceImage); a refusal
                           # becomes .plan-rt-image-missing keeping data-plan-image-src
  utils/researchReport.ts  # research report dialect parser: title/deck, sections,
                           # kpi / bars fences, callouts, `## Sources`, citation
                           # markers, reading time (pure, researchReport.test.ts)
  utils/messageHighlights.ts # `@file`, path, skill and agent mention highlighting
                           # plus local-image hydration (Tauri stat) and the
                           # `data-hydrated` mark the viewer gates on; DOM-free rules
  utils/messageStream.ts   # streamed-text throttle (`useStreamedText`) and the
                           # writing indicator; DOM-free timing rules
  utils/transcriptCaches.ts # cross-mount reasoning text cache + 24ms micro-batching
                            # (`load_rows_reasoning`, ≤128 ids/batch, LRU), tool
                            # list text cache (`load_row_tool_calls`, fetched on
                            # group open) and page prefetch from
                            # `loadSessionMessagePage`; tested in transcriptCaches.test.ts
  utils/turnFlow.ts        # the assistant turn as an ordered flow: tool rounds
                           # grouped by their `text_at` anchor, the prose cut at
                           # those anchors (`groupToolRounds` / `buildTurnFlow`);
                           # pure, tested in `src/utils/turnFlow.test.ts`
  utils/settingsTheme.ts   # palette / glass / voice option tables for SettingsPanel
  utils/settingsModels.ts  # model-list merge, header and limit-input normalisers
                           # for SettingsPanel; pure functions, unit-tested
  utils/payloadFormat.ts   # the inspector panel's payload formatter: a JSON
                           # argument / result laid out one member per line with
                           # its `\n` escapes decoded, tolerant of the clip the
                           # backend marks with an ellipsis; pure, unit-tested
  utils/inspectorWidth.ts  # the right dock's width, 30–80 % of the message area:
                           # the localStorage key, the clamped read and write, the
                           # default; pure, tested in inspectorWidth.test.ts
  subWorkspaceMention.ts   # composer `#folder` token: detector, ranking, the
                           #   "new folder" validity rule, token strip/read;
                           #   pure, tested in `subWorkspaceMention.test.ts`
  composerStatus.ts        # what the composer's status bar states: the draft's
                           #   `#folder` / `+agent` / `/skill` choices before the
                           #   first reply, the frozen folder and session roles
                           #   after it; pure, tested in `composerStatus.test.ts`
  slashCommands.ts         # built-in slash commands (`/plan`, `/research`): the
                           #   registry, exact-draft match, popup rows ahead of
                           #   skills, the built-in-shadows-skill rule; pure,
                           #   tested in `slashCommands.test.ts`
  composerCapabilities.ts  # the `/` capability picker's rows: built-in
                           #   commands (`tool`), skills (`skill`) and
                           #   sub-agents (`agent`) ranked together and labelled
                           #   with their kind; pure, tested in
                           #   `composerCapabilities.test.ts`
  pacing.ts                # human typing rhythm for streamed reply tokens
                           # (the voice layer's transcript half)
  utils/turnFlush.ts       # coalesces a live turn's token commits to one per
                           # animation frame (accumulators stay synchronous,
                           # the terminal write cancels the frame); pure,
                           # tested in `src/utils/turnFlush.test.ts`
  bubbles.ts               # `¶` → two or three message bubbles in one reply
  initiative.ts            # the voice layer's proactive half: when to speak
                           # first, and every reason not to
  pluginForm.ts            # plugin settings draft + validation: the client-side
                           # copy of `plugins/config.rs`'s rules, DOM-free
  notifyGate.ts            # which blocked gate the notification card may answer
                           # in place — its `NotifyGate` plus the buttons
                           # (approval allow/deny, a one-question form's
                           # options), DOM-free + unit-tested
  toolbarLayout.ts         # the toolbar row's width planner: labels → icons →
                           # fold into the "more" panel (plugin menus → Tools →
                           # MCP → Skills → Agents), DOM-free, tested in
                           # `toolbarLayout.test.ts`
  components/              # ChatMessage (the turn shell: renders the flow),
                           # ReplyBody (one prose body of that flow: the DOM
                           # writer, figures, entry fade, reply window, writing pen),
                           # HistoryPanel, SettingsPanel,
                           # SkillsPanel, ToolsPanel, McpPanel, AgentsPanel,
                           # ImportPage (the second-level import page both
                           # panels push: search, check, import),
                           # AgentMissionPanel, MonitorPanel, SecurityCheckCard,
                           # MarkdownPreview, ResumeStrip, TodoList,
                           # TurnContextStrip (the turn's `#` / `+` / `/` choices
                           # as one glyph line in the composer's status bar;
                           # own .css),
                           # PlanReviewModal (plan mode's masked review overlay:
                           # RichMarkdownEditor with the previous-revision diff
                           # paint, submit edit as diff feedback, start
                           # implementation — its own .css),
                           # ResearchReportModal (research mode's read-only report
                           # overlay: sticky scrollspy outline, key findings, KPI
                           # cards, bar charts, callouts, sources with citation
                           # chips, copy Markdown / print-PDF — its own .css),
                           # RichMarkdownEditor (the shared rich-text editor for
                           # the plan review, the prompt editor modal and the
                           # titlebar Markdown editor: markdown-it render,
                           # execCommand toolbar, serialize back to Markdown
                           # through utils/htmlToMarkdown.ts — its own .css),
                           # PromptEditorModal (the one prompt editor dialog —
                           # skill prompt, agent prompt, Settings system message
                           # / personality: a Halo card sheet around
                           # RichMarkdownEditor — its own .css),
                           # PluginManagerModal + PluginManagerPanel (the
                           # main-window manager dialog; PluginField, one
                           # settings control per schema kind),
                           # ImageLightbox (the full-window view of one picture
                           # from a message), ToolCallGroup, Portal,
                           # ActivityRail (the activity panel: head, step
                           # rail, state glyph + connector hairline — own
                           # .css),
                           # AgentCallCard (a sub-agent call as a card: emoji
                           # mark, name + #index, clock + lamp, brief / live
                           # line / answer / mbus voice line / actions — own
                           # .css), StatusMark (a call row's trailing lamp,
                           # shared by ToolCallGroup and AgentCallCard),
                           # AgentThreadLog (one sub-agent thread: summary
                           # panel, message rows, compression divider),
                           # AgentRoomPanel (the meeting room: seats, mbus
                           # topic channel, private thread, composer — own
                           # .css),
                           # InspectorPanel (the right dock: one tool call's
                           # input and output),
                           # TitleBar, Toolbar (with ToolbarMoreMenu, the ⋯
                           # "more tools" panel), RabbitFace (the one rabbit face — empty
                           # state and notify card), DotMatrix (the React seat over the
                           # particle painter — running / thinking /
                           # background status lights)
                           # StartScreen (the boot veil)
  components/VoiceInputBar.tsx # shrunk main-window voice capsule: live dictated textarea,
                           # auto-send on pause, expanding thinking / tool / answer panel,
                           # mid-turn additions (`inject-text`, `.voice-bar-injections`),
                           # stop button in output, continuous-conversation footer toggle,
                           # 6-row tool window, configurable mic toggle, Esc restore
  components/VoiceInputBar.css # capsule layout and `data-voice-bar` frame overrides (token-only)
  components/ShortcutRecorder.tsx # Settings shortcut recorder (click, press chord; Esc cancels,
                           # Backspace clears) feeding `voice_input.toggle_shortcut`
  utils/figures.ts         # figure extraction from a reply: `svg` / `carve` /
                           # `html-fig` fences + raw element tags → invisible
                           # slot tokens
  utils/dotMatrixPainter.ts # the 9×9 lattice itself: masks, patterns, ink,
                           # halo bleed, rAF loop — one renderer for the seats
                           # and the undrawn-figure placeholder
  utils/figureCard.ts      # `.chat-figure` card (sanitised SVG, three.js
                           # canvas, sandboxed frame), save action, card cache
  utils/diagramZoom.ts    # zoom + pan arithmetic for 2D diagram cards; ZoomMemory keeps a card's level across a cache eviction
                           # (Ctrl+wheel, drag, `−`/`%`/`+` buttons); the
                           # transform sits on a stage div, never the viewBox
  utils/htmlFigure.ts      # `<html-fig>`: the sandboxed frame document (CSP,
                           # token `:root`, height reporter) + the standalone
                           # document a save writes
  utils/carve3d.ts         # `<carve>` scene JSON → one shared WebGLRenderer
  utils/figurePng.ts       # SVG / canvas → base64 PNG (styles inlined, 2×)
  utils/svgSanitize.ts     # element allowlist / attribute blocklist for SVG
  utils/mermaidDiagrams.ts # `mermaid` fences → `.chat-mermaid` card (async
                           # render, token colours, save PNG, print re-render)
  utils/fenceLines.ts      # fence scan shared by both extractors: CRLF, list
                           # indentation, dedent, slot column
  utils/slotTokens.ts      # U+2063 slot token ↔ element swap, shared by both
                           # card renderers

src-tauri/
  src/lib.rs               # module list, apply_config, menu actions, `run()` wiring
  src/config.rs            # AppConfig / ModelSettings / SecurityConfig / VoiceConfig /
                           #   VoiceInputConfig / BackupConfig / WebDavTarget / ProviderProfile model,
                           #   AppConfig::endpoint_for (provider routing by model name)
  src/state.rs             # AppState, ConfirmState (per-conversation gate)
  src/window.rs            # single-instance probe, focus_main_window, create_main_window,
                           #   set_window_vibrancy (re-exported from lib.rs as `crate::X`)
  src/voice_input.rs       # voice bar geometry: saves normal frame bounds/maximized/fullscreen,
                           #   clears native backdrop + shadow, shrinks to 560×72 at work-area
                           #   top centre (24px margin), clamps growth height, restores on exit;
                           #   `start_dictation` / `stop_dictation` dispatch `voice_input.engine`
                           #   (local `crate::asr` vs `platform::*_dictation`), tracking which
                           #   engine the open round is on
  src/speech_env.rs        # shared APP_RUN_ENV `py313` bootstrap: find/fetch `uv` from PyPI,
                           #   create 3.13 venv, merge `ready.json`, `uv pip install` voice packages
                           #   (`sherpa-onnx==2.0.4`, `numpy`),
                           #   `speech-env-progress` events, cached per process lifetime
  src/speech_ipc.rs        # Python child process wrapper: `<u32 len><JSON header><payload>`
                           #   binary framing, stdout reader + bounded stderr tail threads,
                           #   hello handshake, materialize script files, kill on Drop
  src/asr/                 # local voice dictation: Rust `cpal` mic capture + 16 kHz resampler
                           #   in `engine.rs` (round transcript merging, `reset-ok` handshake,
                           #   `asr-text` / `asr-error` unchanged, `asr-state`
                           #   `initializing` → `ready` around the model load); `worker.py` runs VAD +
                           #   SenseVoice via Python `sherpa_onnx` on `py313` (stdin reader
                           #   thread, generation-tagged window backlog drop); `download.rs`
                           #   ensures Python deps then downloads model files into `env/asr/`
  src/platform/            # THE only home for platform-specific code — one folder per OS
                           #   (`macos/`, `windows/`, `linux/`, plus any other non-macOS,
                           #   non-Windows unix); only the active target's folder compiles.
                           #   `mod.rs` is the facade every caller uses (no caller writes a
                           #   `target_os` check), dispatched by `cfg`. Domains per OS:
                           #   - window: backdrop / card / work area / context menu / app menu /
                           #     dock restore / present (`present_window`: on macOS a minimized
                           #     window is only deminiaturized and focus waits for the genie —
                           #     ordering it front while it is still miniaturized is a flash) /
                           #     status bar (`setup_status_bar`, `note_turn_state`, `note_gates`,
                           #     `refresh_status_menu`)
                           #   - locale (`locale_tag`), sleep lock (`sleep_lock_apply`),
                           #     PDF engine candidates, fatal dialog (Windows MessageBoxW),
                           #     stale-instance takeover (Windows), code-page decoding
                           #     (`DecodeHint`, `decode_native`, `decode_with_code_pages`)
                           #   - process: pid probes (`pid_alive`/`pid_gone`), file lock,
                           #     spawn flags (`configure_spawn`/`no_window`), job object or
                           #     process-group kill, `script_command`/`plugin_command`,
                           #     `find_with_extension`, `command_exists`, command-line limit
                           #   - shell: `RUN_SHELL_TYPE`/`RUN_SHELL_LANGUAGE`, posix/powershell
                           #     commands, `stdio_wrapper`, `plugin_shell_interpreter`,
                           #     `runtime_spec`, `shell_command_prefix`, `cd_prefixed_shell_code`
                           #   - fs: `lock_key`, `mark_hidden`, `restore_exec_mode`,
                           #     `normalize_input_spelling`, `forward_slashes`, `same_path`,
                           #     `venv_bin_dir_name`, `exe_name`, `path_list_separator`
    macos/                 #   backdrop.rs (NSVisualEffectView main frame + Popover card),
                           #     status_bar.rs (menu bar rabbit: blink plus the random idle
                           #     looks on the same cadence as the homepage face, a smile on
                           #     the same moments it smiles on — `tray_smile()` from
                           #     turn-state, gates, notify cards and `Focused(true)` — plus
                           #     the pointer entering the icon,
                           #     running-session badge with a waiting-gate `!<n>` ahead of
                           #     it, tooltip,
                           #     left click focuses / right-click menu whose live sections
                           #     list the waiting gates, running sessions and pending
                           #     timers, a Recent alerts submenu of the last notification
                           #     cards over New Chat / Open Workspace Folder / Settings… /
                           #     Quit, refreshed by `refresh_status_menu`,
                           #     labels following config.language), menu.rs (native app menu),
                           #     locale.rs, sleep_lock.rs (IOKit), browser.rs, process.rs,
                           #     shell.rs (login shell / zsh), fs.rs
    windows/               #   backdrop.rs (Acrylic / Mica, DWM card rounding, monitor
                           #     work area), context_menu.rs (WebView2 context menu off),
                           #     takeover.rs (close a stale same-workspace instance),
                           #     dialog.rs (fatal MessageBoxW), locale.rs (UI language),
                           #     sleep_lock.rs, browser.rs, process.rs (job object, code pages,
                           #     PATHEXT, PowerShell/cmd shims), shell.rs (pwsh + UTF-8),
                           #     fs.rs (verbatim lock key, hidden attribute, Scripts/)
    linux/                 #   no window backdrop; monitor work area + dock margin; locale.rs
                           #     (env vars), sleep_lock.rs (logind + screensaver over D-Bus),
                           #     browser.rs, process.rs (/proc, process group), shell.rs
                           #     (bash/sh), fs.rs
  src/events.rs            # event-name constants + payload structs (push IPC contract)
  src/event_batch.rs       # frame/window emission queue behind events::emit
                           #   (`app-event-batch`; adjacent token-run merge, 16 ms flush)
  src/ipc/                 # thin #[tauri::command] layer, one module per domain
    app.rs config.rs chat.rs evolution.rs history.rs skills.rs
    plan.rs              #   plan mode: get/set_session_plan_mode, get_plan, plan_save_edit
    research.rs          #   research mode: get/set_session_research_mode, get_research
    import.rs            #   the Skills / Sub Agents import page's two commands
    mcp.rs agents.rs tools.rs workspace.rs update.rs figures.rs notify.rs
    security.rs
    asr.rs                 #   `asr_model_status` / `asr_download_model`
    voice_input.rs         #   `enter_voice_bar` / `resize_voice_bar` / `exit_voice_bar` and
                           #   `start_voice_dictation` / `stop_voice_dictation` forwarders
    off_ui.rs              #   `db()` — awaits a database command on the blocking
                           #     pool (a sync command runs on the main thread and
                           #     would freeze the window while it waits for the lock)
  src/mcp/                 # MCP client: mod.rs (panel service + commands), types.rs,
                           #   config.rs (both rosters), cache.rs (cross-turn tools/list cache), stdio.rs (process pool, JSON-RPC),
                           #   http.rs (SSE / streamable HTTP), tools.rs (invoke, result, schema_cost,
                           #   cap_description)
  src/llm_client.rs        # streaming transport (SSE, retries, headers, ChatMessage,
                           #   sanitize_tool_pairs) shared by chat + sub-agents
  src/http.rs              # shared reqwest clients (catalogue + streaming + backup transfer)
  src/providers/          # model-provider compatibility layer: mod.rs (ProviderAdapter
                          #   trait, resolve(), provider_override, adapter_ids(),
                          #   reasoning-effort adaptation, DeepSeek pass-through),
                          #   openai / deepseek / qwen / kimi / gemini / minimax / glm
                          #   adapters, model_metadata.rs (the embedded model catalogue:
                          #   info / data fallback, parsed once, indexed by normalised
                          #   name, no network at runtime)
  src/executable.rs        # PATH / PATHEXT executable resolution
  src/llm_complete.rs     # chat_completion wrapper: publishes the base, runs the
                          #   engine, calls turn-end cleanup, emits turn-state
  src/llm_complete/
    engine.rs             #   the ReAct loop running on the LlmTurn base
                          #   (ex llm_complete/turn.rs)
  src/turn/               # the LLM turn base, the class-organized tree:
    mod.rs                #   LlmTurn (identity/window_id, frozen config, cancel,
                          #     progress + TurnProgressSink impl, injection inbox,
                          #     budget, emission, InboxGuard, private MCP pool)
    progress.rs           #   TurnProgress / TurnUsage / snapshot DTOs / sink trait
    registry.rs           #   TurnRegistry (session → base, concurrency, supersede)
    guard.rs              #   TurnBudget / ToolFailureGuard (ex turn_guard.rs)
    commands.rs           #   stop / inject / list_active_turns / get_turn_snapshot
    lifecycle.rs          #   turn-end teardown (background tasks, serve, MCP pool,
                          #     terminal transcript row)
  src/agents.rs           # sub-agent types, runtime config, missions, orchestration
  src/agents/
    mission_tools.rs       #   mission-ledger tools (add/update/list/accomplish)
    cli.rs                 #   `cli` backend: headless coding CLIs
    cloud.rs               #   `cloud` backend: remote HTTP agent endpoints
    exchange.rs            #   `.data/tmp/agents` sub-agent exchange area (session/batch/task dirs)
    files.rs               #   `llm` definitions: markdown parse/serialize, scan, sync
    slots.rs               #   process-wide per-agent instance gate for
                           #     `max_per_agent`: mission tasks and parallel
                           #     `call_subagent` calls share the one limit
    thread.rs              #   per-agent durable thread (agent_threads /
                           #     agent_thread_messages / agent_thread_summaries):
                           #     window replay after the summary watermark,
                           #     chat-pipeline compression, per-agent run lock,
                           #     private chat turn (send_agent_chat)
  src/skills.rs            # SKILL.md frontmatter parser, list/save/delete,
                           # workspace skill status (.data/skills.status)
  src/repo_import.rs       # import for the Skills / Sub Agents panels, read from the
                           #   Pages site index (`scripts/gen-import-index.py` writes
                           #   docs/site/import/): `xlbbb-cn/agency-agents` → agents/,
                           #   `xlbbb-cn/skill` → .data/skills/ (+ its scripts/ references/
                           #   assets/); <app_data>/import-cache/ for offline listings
  src/workspace.rs         # hidden `<workspace>/.data` layout (paths + hidden attr)
  src/plan.rs              # plan mode (built-in `plan-mode` skill): the session's plan
                           #   file (.data/plans/<sid>.md, .bak.N revisions, edit diff via
                           #   diffy), the read-only refusal table (workspace + session
                           #   aware), the scratch-script exception (file_actions write
                           #   and one direct run_shell call inside .data/tmp/plan/<sid>/,
                           #   body risk line), the fixed tool payload + the `plan` tool,
                           #   the compiled-in skill body and its one-time seed into
                           #   .data/skills/plan-mode/skill.md
  src/research.rs          # research mode (built-in `research-mode` skill): the
                           #   conversation's report file (.data/research/<sid>.md,
                           #   .bak.N revisions via plan's shared helpers), the
                           #   `research` tool schema + handler and handler-side emit,
                           #   the compiled-in skill body and its one-time seed into
                           #   .data/skills/research-mode/skill.md (the mode is not
                           #   read-only — the normal tool selection stays)
  src/git.rs               # git facts for the titlebar branch mark: `.git/HEAD` read
                           #   directly (worktrees via `gitdir:`), branch list + `git switch`
  src/figures.rs           # assistant figures: `<workspace>/figures/*.png`,
                           #   PNG magic + slug validation, figure / mermaid
                           #   prompt blocks (`prompt_block_for(enhanced)`)
  src/process_guard.rs     # app-wide child registry + process-tree kill / Windows job
  src/security.rs          # injection checks (Settings → Security): the `hello` endpoint
                           #   probe (baseline + model self-report) and the per-request
                           #   user-character accounting written by the engine
  src/tools/               # tool executor, split by feature:
    mod.rs                 #   dispatch/schemas/shared helpers (+ tests)
    execute/               #   execute_tool dispatcher + mission/skill_read/run_shell
    history_recall.rs      #   `history_recall` tool: recent / grep / read this session's own stored
                           #     messages — the verbatim record behind a compressed summary
    memory/                #   memory tool: mod.rs, entry, load, hint, write, consolidate,
                           #     sweep, gate (admission gate), trace (per-turn structured trace incl. compression passes + checkpoint fate),
                           #     handler, panel (session/user/repo + "all" fan-out)
    file_actions.rs        #   file_actions handler, backups, diff compare, and the
                           #     session's `#` sub-workspace sandbox
    patch.rs               #   LLM-hardened unified patch parser/applier
    paths.rs               #   workspace sandbox + shell cwd validation
    process.rs             #   command building, run_command_timed (one runner: process-group spawn, piped readers, tree-kill timeout), child output decoding
    serve.rs               #   `run_shell` serve processes (start/list/stop)
    risk/                  #   risk gate: parse → normalized tree → recover → score → rule table
      mod.rs               #     L0-L6 levels, syntax gate, weighted score + penalties, report
      ast.rs               #     normalized tree: Node { kind, name, args, position, raw }
      bash_parser.rs       #     hand-written bash lexer + recursive-descent parser with recovery
      pwsh_parser.rs       #     PowerShell parse via a child `pwsh` process
      pwsh_parse.ps1       #     the child script: Parser::ParseInput → JSON errors + commands
      rules.rs             #     blacklist rule table (id / severity / languages / match / contribution)
    search.rs              #   integrated search engine
    scripts.rs             #   run_shell script library (resolve, header metadata, approvals)
    timer.rs               #   delay timers (fire → resume a session; a fired one
                           #   snoozes, + tests)
    todos.rs               #   todo lists (+ tests)
  src/plugins/            # plugin runtime: bridge/ (mod = Bridge state + entry points,
                           #   policy = plugin.json ipc block, args, chat = native chat_* verbs,
                           #   catalog = native verb list), bus, instance, manager, package,
                           #   page (config_page over the `pluginpage` scheme), tool
  src/utils/knowledge_graph/  # `knowledge-graph` crate (workspace member, NOT part of the tool set)
    Cargo.toml             #   own package: async-trait + neo4rs; the app crate does not depend on it
    src/lib.rs             #   `KnowledgeGraph` trait + re-exports
    src/settings.rs        #   Engine + Settings (module-owned; no AppConfig fields)
    src/neo4j.rs           #   Neo4jRepo over the `neo4rs` driver
  src/mcp.rs               # MCP transports/log; panel warmup pool + per-owner McpSession (turn/task)
  src/storage/            # backup storage targets: mod.rs (StorageBackend trait, key
                          #   validation, storage_from_config), local.rs (a directory),
                          #   webdav.rs (PROPFIND / MKCOL / PUT + MOVE / GET / DELETE)
  src/backup.rs           # backup archive (zip layout, staging) + delivery to the
                          #   configured storage target, prune, import/restore, the
                          #   automatic backup scheduler (backup.auto_hours, state in
                          #   <app-data>/backup-auto.json, backup_auto_status);
                          #   workspace-tagged archive names (slug + path hash6),
                          #   list/prune scoped to the current workspace's prefix
  src/agents.rs            # sub-agents, orchestration, missions
  src/db/                  # SQLite, split by concern (paths stay `crate::db::…`):
    mod.rs                 #   connection open (WAL, busy timeout, lock), schema + its verifier
    history.rs             #   transcript rows + their turn ids, attachment payloads, sessions,
                           #     session meta, summaries, search
    logs.rs                #   interaction log: payload packing, the prompt chain, compaction
                           #     and retention (the `api_requests` table lives with it)
    monitor.rs             #   what the Monitor panel reads: interaction queries, session stats
    archive.rs             #   the turn archive: a derived projection of `history` into
                           #     turn_message / turn_reasoning / turn_toolcall / turn_context,
                           #     written with the row and read by the transcript page
    archive_tests.rs       #   its test module (`#[cfg(test)]`), next to the code it covers
    tests.rs               #   the storage test module (`#[cfg(test)] mod tests;`)
                           #   Layering: `db/` never imports `tools/`, `llm_*` or
                           #   `plugins/` — a side effect that must sit inside a
                           #   delete (cancelling the session's timers) is passed
                           #   in by `ipc/` as a callback (`delete_history`'s
                           #   `after_rows_deleted`)
  src/util.rs              # shared helpers that used to be per-module copies:
                           #   clocks, truncation policies, slugify, lock recovery,
                           #   `walk_files(root, max_depth, skip)` (depth-limited,
                           #   sorted file walk; the caller owns the skip policy)
  src/logger.rs            # file + println AppLogger (dated app-<date>.log)
  src/html_pdf.rs          # exports → PDF: headless Chromium (Edge/Chrome),
                           #   private profile per run, polls the file for %%EOF
  capabilities/default.json
  tauri.conf.json
  Cargo.toml

scripts/sync-version.cjs   # 3-way version sync (pkg / cargo / tauri.conf)
scripts/gen-wiki.mjs       # docs/wiki/*.md → docs/site/wiki/**.html (+ link/anchor check)
scripts/gen-import-index.py # packages xlbbb-cn/agency-agents + xlbbb-cn/skill into
                           #   docs/site/import/<source>/index.json + files (--self-check)

docs/                      # docs/ itself is not published; only docs/site/ is
  site/                    # GitHub Pages landing page — plain HTML/CSS/JS, no build step
    index.html             #   single page; zh-CN markup + EN dictionary in assets/site.js
    assets/site.css        #   tokens mirrored from src/App.css (docs/agents/interface-design.md contract)
    assets/site.js         #   theme, language, OS detection, copy buttons
    assets/wiki.css        #   doc pages: layout + prose; colours come from landing.css tokens
    wiki/                  #   generated doc pages (gitignored): zh at root, en under /en/
    import/                #   generated import resources (gitignored): <source>/index.json + files
    404.html               #   Pages 404 (self-contained, absolute /ai-chat/ links)
  wiki/                    # docs source of truth: nav.json + en/<slug>.md + zh/<slug>.md
  gen.py                   # generates site/architecture.html (layers / one turn / sub-agents)
  store/                   # Microsoft Store runbook, privacy policy, certification notes
```

## Where the policies are

- Skills path isolation, the tool family and dangerous commands, turn guards
  (rounds / tool calls / repeated failures), parallel tool calls, turn identity:
  [`turn-policy.md`](turn-policy.md#tools--dangerous-commands).
- Composer attachments (`@` files, paste / drop, PDF mentions) and the voice
  humanization switch: [`turn-policy.md`](turn-policy.md#composer-attachments-paste--drop).
- The composer's `#` sub-workspace — what it pins, what it confines, and why the
  workspace keeps one shared `.data`: the "Composer # sub-workspace" bullet in
  [`architecture.md`](architecture.md).
