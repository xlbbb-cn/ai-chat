This page covers the window layout and a complete chat turn: how models are configured, how messages and attachments are sent, when context is compressed, and what each message button does.

## Window layout

The app uses a frameless window with a custom title bar:

- The left side shows the current workspace folder name with a thin red underline; inside a Git repository the current-branch mark follows it (click to switch local branches — see [Workspace and Data](Workspace-and-Data)).
- The middle is the drag region (`data-tauri-drag-region`); double-click maximizes/restores.
- On macOS the window buttons are the platform's traffic lights — 12px red / amber / green dots in close / minimize / maximize order, with the native `×`, `−` and zoom-triangle glyphs appearing only on hover or keyboard focus — and they sit on the left. Windows and Linux keep the neutral minimize / maximize / close icon buttons on the right.
- While sleep lock is active, the right end of the bar — just left of the `⋯` menu — shows a hairline square holding only a bolt: the machine will not sleep while a timer is pending or a reply streams; hovering shows the state, with the running time during a turn.
- On Windows and macOS, the microphone button just left of the `⋯` menu is **Voice input**; it is not shown on Linux.
- The `⋯` menu contains: open app data directory, open workspace directory, open workspace data folder (`.data`), export backup, restore backup, Markdown editor, report an issue, About Rabbit Chat Studio.
- On macOS the app additionally shows the native menu bar (File / Edit / Tools / About). On Windows and Linux no native menu bar is drawn — the title-bar `⋯` menu above is the only menu, and the webview handles the clipboard shortcuts natively.
- macOS also puts a rabbit status icon in the menu bar (a template bitmap whose home-screen face blinks every 4.6 s): left-click brings the main window back and focuses it, the right-click menu offers New chat / Quit (labelled in the UI language), and the icon's title is a badge counting running chats, driven by the same turn state. Only the primary instance creates it; it is drawn at about 14pt, four fifths of the 18pt menu bar height.
- With the glass appearance enabled, the window is transparent and the desktop behind it is blurred by the system (Acrylic with Mica as the fallback on Windows, the system's vibrancy material on macOS); only the chrome turns translucent, `.messages` keeps the opaque canvas so reading is unaffected. Settings → Appearance drives the level live, and hosts without a backdrop keep the opaque canvas.
- An empty chat (no messages yet) shows a hopping smiley face; while the self-evolution "nap" pass runs it is replaced by its progress line (phase, round, tool calls), and a finished pass leaves a clickable result bubble.

Top toolbar:

| Button | Purpose |
| --- | --- |
| New Chat | Clear the current session and create a new `session_id` |
| Agents | Sub-agent list and orchestration settings |
| Skills | Workspace skills, enable/edit |
| MCP | MCP server management |
| Tools | Built-in tool toggles, auto-accept |
| History | Search, favorite, archive, rename, delete sessions |
| Settings | Appearance, API & Model (incl. Security check), System Message, Humanization & Voice, Advanced settings (Advanced & Run, Backup, Debug), About & Updates |
| More tools (`⋯`) | Appears only while something is folded; the folded card lists exactly what was folded (folded built-in tools / plugin menus) — no repeat of the row, and no History or Settings |

The small number next to a button is the number of enabled items (skills, MCP servers, tools, agents). The side-panel lists share one row language: transparent rows, inset hairlines, a hover fill, relative timestamps, and the orchestration rows folded behind a single disclosure — only **Enable mode** stays visible.

The toolbar shrinks itself to its own available width: entries that no longer fit fold in this order — plugin menus → Tools → MCP → Skills → Agents — into the `⋯` folded card while the labels stay; the labels only go (icons only) once the bare icon row already fills 80% of the available width. Plugin menus are capped at three in the row; the rest fold from the start. History and Settings never fold, and New Chat keeps its label at every width. A plugin menu with several entries carries a `⌄` caret (it opens a dropdown); a single-entry menu is a plain button.

## Voice input

Available on Windows and macOS only, from the microphone button just left of the `⋯` menu on the titlebar:

1. **Current chat by default, new chat only on home**: if the current session already has messages, clicking the microphone enters voice mode right inside it — no new session is created. Only from the empty home view (no messages yet) does it run the normal New chat path (with background handoff protection) to start a fresh session. The main window itself then shrinks into a `560×72` rounded capsule at the top centre of the current monitor's work area (24px from the top). No separate window is created.
2. **Dictation engine**: **Settings → Humanization & Voice** holds the humanization block (tone rules, personality, proactive check-ins — moved out of System Message) and every voice setting with its master switch — off hides the titlebar microphone entry. A turn started from the voice capsule is a *voice-originated turn*: the backend applies the humanization layer to it by default and asks for a short, speakable reply (`prompt::voice_turn_note` in the per-turn tail), even when the typing-side Humanization switch is off. The engine choice: **Local · SenseVoice** (the default) runs SenseVoice-Small int8 through sherpa-onnx inside the app — offline, no speech key; its three model files (≈230 MB) are downloaded on demand from the official URLs into `<app_data>/env/asr/`, and the same row shows the model status and the download button. **System dictation** leaves recognition to the OS: Windows sends `Win+H` (the built-in Voice typing panel; enable voice typing / speech recognition privacy on first use), macOS sends AppKit's `startDictation:` action (enable **System Settings → Keyboard → Dictation**). No Web Speech API is used. Linux does not show the button.
3. **Auto-send after a pause**: about **1.8 seconds** after recognised text stops changing, dictation stops and the message is sent. Press **Enter** or click the right wave button to send immediately; click it during generation to stop the reply. Microphone input can be turned on or off at any time inside the capsule with a shortcut (default **Ctrl+M**; re-record or clear it to disable in **Settings → Humanization & Voice**): off stops dictation at once, leaving the ASR idle with no input, and it applies while listening, thinking and answering; closing the mic while the field holds text sends it as the turn during listening (the answer then runs with the mic off) or appends it to the running turn during output; press it again to reopen dictation, keeping the text already in the field and continuing after it.
4. **Height grows with the output**: on send the capsule expands downward to show the thinking tail (its body folded to 2 lines, following the newest lines), tool/action steps with their status (at most six rows at once; a new step scrolls the list up, old rows fading out at the top and the new one fading in at the bottom), and the streaming answer, capped at 72% of the work-area height (at most 540px) with an internally scrolling process area. When the turn finishes the panel stays on screen — the result remains readable while the capsule listens again — until you submit the next question; speaking again or the wave button replaces it and continues voice follow-ups in the same chat. **Continuous conversation** is on by default: the capsule starts listening again after every reply; turn it off in Settings → Humanization & Voice or with the capsule footer's Continuous button (both write the same config field) — off pauses listening after each round until you click the wave or the footer button. The capsule wears the Cult UI “Halo” material: a 1px gradient rim (slow-spinning while listening) over a frosted gradient fill, with a 1px loading line scanning the row's bottom edge while listening or a turn runs (hidden when paused or the mic is off); the round wave control, thinking card and footer buttons share the material. All continuous motion is removed under `prefers-reduced-motion`.
5. **Restore the full window**: press **Esc** or click the blue rabbit face to restore the previous size, position, maximized state and glass backdrop; the new conversation and reply stay open in the main window.
## Appearance and chat background

Every choice in Settings → Appearance **previews immediately**: palette, glass and language apply the moment you pick them and are written to `config.json` on **Save Changes**; a chosen chat background is copied into the app data directory and shown right away, and is persisted the same way.

- **Color mode**: follow the system, or force light / dark.
- **Palette**: `default`, `cream`, `macaron` (pink-and-white macaron tints with a rose accent). All three carry light and dark token sets; only a palette tints the chat area with a faint same-family wash and retints every nested card (the running card, reply nesting, footer, composer top edge) — it paints the surfaces inside its own scope, so it works without the glass effect.
- **Glass**: `off` / `subtle` / `standard` / `strong`, **`off` by default**. With glass on the window frame turns transparent — the system backdrop shows the blurred desktop when it provides one (Acrylic / Mica on Windows, the vibrancy material on macOS), Linux shows the app's own soft wash; `.messages` keeps the opaque canvas by default and only takes the photo when a background is set. `off` is not "nothing is painted": the title bar, toolbar and panel headers get an opaque **faux glass** band mixed from `--c-surface` / `--c-text` (5% ink on a light surface, 2% on a dark one, still keeping `--c-muted` at 4.5:1), and `backdrop-filter` is literally `none` — not even a `blur(0px)`, which would still allocate a backdrop layer. Under software compositing (a remote desktop or a machine without hardware compositing) a full-window scroll ran 30 fps at the old `off` and 15.7 fps at `standard`; it now runs 60 fps, and every measured value at `standard` is unchanged, so nobody who likes the blur pays for this. A config file that already exists is stamped `standard` on load, so only a fresh install starts at `off`. The side panel and the Settings page are opaque at every level: they hold the 13px text and never show what is behind them.
- **Chat background**: lays only over the message area, never the toolbar or composer. The chosen photo is copied into the app data directory (`backgrounds/chat-background-<id>.<ext>`), so moving or deleting the original afterwards changes nothing; **Use the default wallpaper** brings back the built-in one (copied into `backgrounds/` on first use too). The photo is cover-cropped under a thin white veil that holds the contrast down; if the file is missing the UI simply has no background and offers to pick another. The background travels with configuration backups.

## The notification card

When a turn settles (success or failure), the assistant asks a question, or the app waits for an approval — and the main window is minimized or unfocused — a card slides into the bottom-right corner:

- It is the app's own frameless **webview window** (fixed 348 × 82), floating at the bottom-right of the work area. It **never takes focus**: your current application stays in front, and the card hides as soon as the main window gains focus.
- It dismisses after 6 s, paused while the pointer is over it; if the card's webview never answers it is force-hidden after 30 s.
- Its one interaction is a click: hide the card and bring the main window back (un-minimized, focused).
- The body is the first reply line or the error text, squashed to one line and capped at 160 characters; `done` / `error` / `ask` / `confirm` only color the title.
- Sound is a separate channel: success plays the *session finished* sound, failure and asks play the *message* sound. With the window in front a success is silent and a failure only sounds (no card); a turn the user stopped sends nothing at all.
- The master switch is **Settings → Advanced & Run → Allow notifications** (`config.notify_when_hidden`, default on). The card window is prewarmed a few seconds after startup, so a very early notification waits for it to mount instead of showing blank.

## Model configuration

See [Quick Start](Quick-Start) for the first-run setup; this section explains what each field does.

### API & Model

| Field | Purpose |
| --- | --- |
| Base URL | OpenAI-compatible root, e.g. `https://api.openai.com/v1` |
| API key | Sent as `Authorization: Bearer <key>` |
| Model | Default model for the current chat |
| Model list | All ids available in the bottom model picker |
| Fetch Models From API | Calls `/models` and matches the capability catalogue (the button spins while both load) |
| Add Model Manually | Add an id when the provider has no `/models` |
| Context window | Token window for the selected model; used by compression and the context-usage figures |
| Model capabilities | Tools, reasoning, vision, files, audio, open weights, deprecated |

### Capability badges

Capabilities come from a model catalogue the app ships with — generated from OpenRouter's public model list and compiled into the program, so nothing is downloaded and there is no cache to refresh. Entries are stored under normalised names (lowercase, flattened), so a lookup is exact first and only falls back to the similarity scorer for unknown ids. Matches are shown as badges and stored in `config.model_metadata`. They affect:

- the icons in the model picker;
- which attachment types the picker allows;
- whether the **Thinking Depth** selector appears;
- the agent context budget.

Settings shows "Matched <name> · N% similarity"; use it to judge whether a fallback match is trustworthy. If nothing matches, the app stays permissive and does not block attachments.

### Advanced parameters

**Settings → Advanced & Run**:

| Parameter | Description |
| --- | --- |
| Temperature | `temperature`, 0–2; empty = provider default |
| Top P | `top_p`, 0–1; empty = provider default |
| Max completion tokens | `model_settings.max_complete_tokens`, per-reply limit |

Two different limits:

- **Context window** (`model_context_lengths`) is "how much the whole conversation can hold";
- **Max completion tokens** is "how much this one reply can generate".

### Thinking depth

When the model is marked as reasoning-capable, or already has a stored depth, a brain-icon selector appears next to the input:

- Default (send nothing; the provider's own default applies)
- Off
- Low / Medium / High / Max

The choice is stored per model in `config.model_reasoning_effort[model]` and sent as `reasoning_effort`. **It is translated before it leaves the app**: the catalogue records which depths each model accepts, and the one you pick is sent as it is when the model lists it, otherwise as the nearest one it does — a missing Medium is sent as High, a missing Max as the highest depth the model has, a missing Low as its lowest. The one choice that can be dropped is **Off**: it is only sent when the model can switch thinking off, and it is greyed out for a model that cannot. A model the catalogue does not know gets your choice exactly as you picked it.

Because the app adapts the value, you normally never need to fall back to **Default**; use it when you want the provider's own default depth.

## Sending and streaming

- **Enter** sends; **Shift+Enter** inserts a newline.
- Type **`@`** to reference a workspace file and **`/`** to open the capability picker — built-in commands, workspace skills and (in a new conversation) sub-agents; both open a picker that never steals focus (see [Composer mentions](#composer-mentions-file-capabilities-folder)).
- An **`agent`** row picked from `/` writes `+agent` and embeds that sub-agent role in a new conversation, and **`@@name`** addresses a file in `.data/tmp`; pasting or dropping a file into the composer copies it there and attaches it as an `@` mention.
- **An assistant reply is one flow, in the order things happened**: the thinking block, the working plan, the plan file, each tool round and each stretch of prose stand in one column. Prose sits bare on the canvas; adjacent interaction blocks gather into **one activity panel** (`--c-surface`, 1px hairline, 4px radius) whose steps each stand on a 24px rail (state glyph: spinning arc while working, check when done, x on error, hollow ring while waiting, ring-with-dash when skipped; a 13px `--c-text` step title with its time). The turn's **first panel** opens with one activity head line: state, `Thinking` → `Thought for Ns`, a summary (`N tool calls · a/b todos · N running in background`), the live timer and a chevron — clicking it folds the whole block to a single summary line. A tool round has its own fold on its title row (the "N tool calls completed" title, the round's time and a chevron): folded by default — a running round included — and only a click on that row opens or closes it; while folded only that title line is in the DOM, no tool-row nodes. Opened, it lists one row per call (kind glyph, name and target, one detail line, a status lamp on the right; click a row to inspect its input and output in the right dock). Other steps (thinking, todos, background) do not fold individually.
- **Background work is grouped, not sprinkled**: running background tasks and serve processes close the flow (below the newest tool round), with running/waiting counters and cancel/stop buttons. Their results are delivered to the model — they are not printed into the transcript as chat bubbles.
- The newest assistant reply mirrors the session's **working plan** as a step right after the thinking block: the title `Plan · <name>`, a 3px progress track with a completed/total counter, and the item list (completed / in progress / pending / cancelled, with an optional description). It restores with the session, so a reloaded conversation still shows the current plan; older replies stay clean. When the turn ends by waiting on a timer or an external event, the open todos are suspended instead of being reported as finished, and the `[goal:DONE]` control marker never appears in the bubble.
- **A sub-agent call is a card** (`kind: "agent"`), not a tool row: emoji avatar, name and `#index` (the shared `.card-count`), clock and lamp, the brief (with `in cwd`), a live line (the running tool, thinking count at the right), the answer or error, the last mbus voice line (`←/→`, channel, body, `N sent · N received`) and a **Chat** action that opens the agents panel on that task's conversation; a skipped task dims the whole card and drops the action.
- Each turn footer reports what the turn cost: tokens and, when the provider prices them, the amount — next to the latency.
- Replies stream over SSE; the send button becomes **Stop** while generating. Each ~110 ms flush fades in the run of text it added as one piece (a single `.stream-chunk` span). The old per-character spans are gone: an opacity animation on inline spans is not composited, so they repainted the reply on the main thread every frame and dropped frames on long answers. The writing pen always ends the flow — at the end of the body below the newest tool round: inline in the stretch that is being written, and on its own line at the flow's end between rounds.
- **The composer stays usable while a turn streams.** Pressing Enter then appends your text to the *running* turn instead of starting a new one: it is delivered as a `user` message at the next request boundary, announced in the transcript as an injected update. If the reply has already made its last request, the window is closed and your text is re-sent as a normal next turn.
- **The composer is one Halo card**: `.input-row` holds the card (`.composer-frame`); the two conversation modes are switched with the built-in slash commands `/plan` / `/research` typed in the field — there are no composer buttons. Expanded, the row itself becomes the card (`.input-row.composer-multiline` takes the border, radius, `--c-field` fill and 6px padding while `.composer-frame` steps out with `display: contents`); the textarea takes the first line and the `@ file` / `/ capability` / `# folder` strip plus the controls group sit on the second. The card always wears two 1px layers: a **gradient rim** (HaloInput — `::before` cut to a ring with `mask-composite`: `--halo-rim-card` at rest, brighter on focus, a slowly turning accent conic while a turn runs) and a **bottom-travel beam** (BorderBeamInput's `line` — `::after` along the card's bottom edge: `--halo-beam` at 5s at rest, `--halo-line` at 1.8s while a turn runs; `prefers-reduced-motion` freezes both). The textarea is borderless and the pickers draw no box of their own inside the card; the send button is a 34px glyph square (↑ send/append, ■ stop, ⟳ stop-and-summarize). The transcript reads in one centred column (`--chat-measure`, 980px) and the composer band takes the same measure; while the right dock is open the column re-centres in the width left of it. A reply's action buttons (copy reply / export PDF / save figures / delete / fork) stay hidden until the message is hovered or focused, while the usage line stays visible.
- Stop cancels the turn: the main agent stops, sub-agent process trees are killed, and remaining tasks are marked as skipped.
- Reasoning models open the flow with a **Thought Process** step: its body is always shown (12px `--c-muted`, at most 108px with its own scroll) and the right of the title row shows how long this phase took (tool calls and an answer-less ending count too; persisted with the session — reopen the conversation and it still shows the thinking time of that turn); the live state shows in the activity head's sweeping `Thinking` label and timer.
- Workspace **file paths** in assistant replies render as clickable accent links (a `/` or `\` separator plus a file extension, starting at a line start or after whitespace; `and/or`, URLs and fenced code blocks do not match); clicking reveals the file in its folder. **Local image paths** render as images (through the same sandbox as opening targets, with an extension whitelist and an 8 MiB cap).
- Code blocks have a copy button; math is rendered with KaTeX.
- You **can switch away while generating**: starting a new chat or opening another history session hands the turn to a background driver — its history row shows a **Running** badge with elapsed time, switching back re-attaches the live transcript, **Stop** stops only that turn, and each conversation keeps its own draft. See [Sessions and History](Sessions-and-History#a-reply-keeps-running-in-the-background).

### When the stream breaks

Long thinking streams are not killed by a wall clock: requests run without a total timeout and only use a 120 s read timeout. On top of that:

- transient HTTP statuses (429, 5xx) are retried, honouring `Retry-After`;
- a mid-stream disconnect is retried even after tokens streamed — the dead attempt's tail is dropped first;
- a reply truncated by `finish_reason: "length"` is continued once or twice instead of ending silently;
- a stream that closes without `finish_reason`/`[DONE]` is treated as an error, not as a finished answer;
- after three attempts the turn fails with the error visible in the transcript.

## Composer mentions (`@file`, `/` capabilities, `#folder`)

The composer has three inline pickers; they replaced the old paperclip button:

- **`@` — reference a file.** Typing `@` at a word boundary opens a popup listing the workspace files (hidden and `.gitignore`-excluded paths skipped, capped at 20 000 entries). `↑`/`↓` move, `Enter`/`Tab` accept, `Esc` closes; the popup never takes focus. Accepting inserts `@path` into the text.
- **How the file travels is decided when the message is sent**, and each row says which it will be. No badge: the bytes travel (text is inlined, an image or audio the model takes becomes a content part). A `text` badge: the backend converts the file to Markdown first — a PDF, an office container, a parser plugin's format — so `#2` counts its own unit. A `path` badge: **nothing travels** — the model gets the path and opens the file itself with a tool. That last case is the old `&path` reference, merged into `@` because the right behaviour depends on the file and the model, not on a character the user had to pick before knowing. A path holding a space, `#` or `@` is not offered, because the token could not represent it.
- **`/` — the capability picker.** Typing `/` lists what a message can call on, each row carrying its kind as a badge: **`tool`** (built-in commands such as `/plan`, which run at once), **`skill`** (the workspace skills under `.data/skills`; accepting inserts the plain text `/skill-name` — nothing is attached, the model resolves the token with its `use_skill` tool at run time) and **`agent`** (embeddable sub-agents, offered only in a new conversation; accepting writes `+token` at the draft's head).
- **`@@` — address a temp file.** Files under `.data/tmp` (pastes and drops) are reachable as `@@name`, so a long path never has to be typed.
- **`+agent` — the role token.** Picking an `agent` row from `/` in a new conversation writes `+agent` at the draft's head and starts the turn with that sub-agent's role, without opening the Agents panel; there is no separate `+` popup any more. When the whole message is a `/skill-name` token, your bubble shows the skill's name rather than blank.
- Only one popup is open at a time: inside a word the `@`, `/` and `#` grammars are mutually exclusive, so no stacking rule is needed.

### Line ranges

A `#` suffix narrows a text attachment to specific lines:

| Mention | Attaches |
| --- | --- |
| `@src/main.rs` | the whole file |
| `@src/main.rs#12-24` | lines 12–24 |
| `@src/main.rs#12-` | line 12 to the end of the file |
| `@src/main.rs#12` | line 12 only |

Files that cannot be sliced by lines (images, binaries) attach the whole file and say so.

### PDF and office mentions count pages or units

A PDF has no lines, so its `#` suffix counts **pages**. The four office
containers count their own unit instead — a paragraph in Word/ODT, a slide in a
deck, a worksheet in a workbook:

| Mention | Converts |
| --- | --- |
| `@paper.pdf` | the first 60 pages |
| `@paper.pdf#2` | page 2 |
| `@paper.pdf#2-5` | pages 2–5 |
| `@paper.pdf#2-` | page 2 to the last page |
| `@report.docx` | the whole document (cut at 60k characters) |
| `@report.docx#3` | paragraph 3 (`#3-7`: paragraphs 3–7) |
| `@deck.pptx#2` | slide 2 |
| `@book.xlsx#1` | worksheet 1 |

The pages are rendered to **Markdown text** by the built-in `pdf2md-rs` converter and inlined into the prompt like any text attachment — no model capability is involved, so a PDF mention works with models that have no **Files** badge. Details:

- A progress strip above the input shows the conversion ("converting `paper.pdf` — page 3 of 30", or "slide 2 of 12" for a deck) and clears when it finishes or fails.
- Conversions are cached at `<workspace>/.data/tmp/pdf/<name>-<digest>.md` (PDF) and `<workspace>/.data/tmp/doc/<name>-<digest>.md` (documents); the same mention reuses the cache, and a converter upgrade invalidates it.
- The prompt copy is capped at 60k characters; the cache file always holds the full conversion, so a tool can read the rest later.
- `.docx`, `.odt`, `.pptx` and `.xlsx` are converted in-process by `src-tauri/src/doc_mentions.rs`: Word/ODT become paragraphs (table rows as `a | b`), a deck becomes one `## Slide N` section per slide, a workbook one Markdown table per sheet. The converters live in a registry, so a parser plugin can contribute a format later.
- Containers this build cannot read (`.doc`, `.xls`, `.ppt`, `.epub`, `.rtf`) are not offered as content: the path travels instead and the assistant parses the file itself.
- A failed conversion (encrypted, scanned, page past the end) is reported per mention and never blocks the message.

### What a mention becomes on send

On send, every `@path` is materialized into an attachment — the capability rules below still apply:

| Kind | How it is sent | Required model capability |
| --- | --- | --- |
| Text (`txt`/`md`/code/log/JSON/CSV…) | Inlined into the prompt | None; any model |
| Image (`png`/`jpg`/`webp`/`gif`/`svg`…) | `image_url` content part | Vision |
| PDF (`pdf`) | Converted to Markdown and inlined (see above) | None; any model |
| Audio (`wav`/`mp3`) | `input_audio` content part | Audio |

Details:

- The popup only offers what the current model could receive; a materialized attachment the new model does not support is removed with a message naming it. PDFs stay in the popup for every model, because they are sent as text.
- Text attachments keep their original text for display and are also inlined into the request.
- Images/PDFs/audio are sent as `data:` URLs or base64; large files significantly increase the request size. Size caps: 8 MiB for text, 24 MiB for binary/image mentions (before base64).
- Attachments belong to the **current input box**; a timer auto-resume does not pick up attachments you are still editing.
- In the transcript, sent messages highlight `@path` tokens (including `#line` ranges) and `/skill-name` tokens as accent chips; the attachments themselves are no longer listed separately under the message.

## Context usage and compression

The share of the context window used by the current request is no longer drawn as a thin bar above the input; the numbers are still reported per request and feed the compression decision and the token statistics under a finished reply:

- The window is resolved from `model_context_lengths[model]` → `model_settings.max_tokens` → a default.

When the request gets close to the window (a predictive pre-check at ~4 characters per token, tools included, plus a saturation guard), the backend compresses automatically:

1. Keep a window sized against the compressible text (about a third of it, floor 6,000 tokens, ceiling ~12 messages), starting on a clean round boundary.
2. Summarize the older history with the main model into a 7-section compact record (completed work, decisions and reasons, files and identifiers, errors and fixes, every user message, pending and next step, live state); tool rounds collapse into a one-line ledger, and a mechanical line summarizer stays as the fallback so compression never fails a turn. The gate is mechanical: too few sections, a dropped section the previous summary carried, unfinished work described as finished, or a file/symbol the transcript never contained → refused, and the mechanical ledger keeps both ends.
3. Inject the summary as a user message with continuation framing, before the remaining history — the prompt-cache prefix stays stable.
4. Persist the summary with the messages it covers; the next turn verifies the boundary and drops the summarized prefix, and a stale summary is discarded instead of applied.
5. If the provider answers with a context-overflow error anyway, the turn hard-compresses once and retries once.

This is not "history loss": the original messages remain in SQLite; they are simply not all sent to the model anymore. The summary message also names the read-only `history_recall` tool, so a detail the summary dropped can be read back verbatim (`grep` by text or regex, `read` by id or id range) instead of guessed.

## Drawings in replies

The assistant can draw, and a drawing arrives as a card in the transcript:

| Kind | Fence | Notes |
| --- | --- | --- |
| Diagram | `mermaid` | Flowchart, sequence, class, state, ER, gantt, pie, mindmap and timeline source, rendered by the transcript; the fence line becomes the caption |
| Flow chart | `flow` | JSON nodes/edges; the layout is computed (dagre) and colours come from the interface tokens, so light/dark and every accent follow |
| 3D scene | `carve` | Boxes, spheres, cylinders, planes, edges and labels with real shading and a contact shadow; drag to orbit |
| 2D SVG | `svg` | Inline vector diagram using the UI tokens |
| Dynamic figure | `html-fig` | A sandboxed frame for anything that needs motion or interaction; it is CSP-restricted, has no network access and only runs after you accept the execution gate |
| Link card | `webbrowse` | One `http(s)` URL; the card opens it in your default browser, and only when you click it |
| File card | `webfile` | One workspace-relative path; opens the file in its own app (documents, images, media) or shows it in the folder — a file that could run (`.exe`, `.bat`, `.ps1`) is never opened |

- With the enhanced drawing toggle off, no drawing instructions are injected: the assistant stops drawing on its own, but a `mermaid` block you paste yourself still renders.
- Flow charts can animate (`flow` sends a packet along each edge, `step` reveals ranks in order) without running a script, and `prefers-reduced-motion` is honoured twice — at build time and inside the emitted style.
- Every figure has a save button — `mermaid` diagrams included: static drawings and diagrams save as PNG, dynamic ones as HTML. A diagram is saved as it is drawn on screen (its palette is baked in); the assistant message's own button saves every card in the reply.
- A drawing never leaks into the code path: it is rendered in the card, not in a code block above the answer.

## Pictures in replies

A picture in a reply is shown at a **420px** cap (the same ceiling a figure card gets) and scales by its own aspect ratio, so nothing is cropped — a 400×1200 capture renders 140×420 with the whole image still visible.

Click one and it **opens whole**: the layer fits the window (`≤ 100vw - 96px` × `100vh - 128px`), and `Esc`, the scrim and the `×` all close it, with focus returning to the picture. A workspace image also gets "Show in folder"; a remote or inline one has only the close control.

An image attachment in a user turn opens that same layer instead of a new window.

## Message actions

Hover over a message to see its buttons:

| Button | Where | Action |
| --- | --- | --- |
| Retry | Unfinished user message | Re-send that user message (e.g. after an error/interruption) |
| Export PDF | Assistant message | Write the rendered message to a PDF file (no print dialog) |
| Save | Drawing / diagram card | Save the figure as PNG (static drawings and `mermaid` diagrams) or HTML (dynamic) |
| Delete | Persisted message | Delete that row from the database |
| Fork | Persisted message | Create a new session ending at that message, keeping the earlier context |

User attachments show as filename pills; images show thumbnails.

## Timer bar

When the assistant creates a delayed task with `timer_set`, a timer bar appears above the input:

- Each chip shows a label and countdown.
- Click `×` to cancel.
- A timer belongs to the session that created it. If it fires while you are in another session, a notice offers to insert its prompt into the current input box.
- Pending timers are mirrored to `<workspace>/.data/timers.json` (per workspace); after an app restart they are re-armed, and overdue ones fire immediately.
- While timers are pending or a reply is streaming, the app asks the OS to stay awake; a **Sleep blocked** badge on this bar shows while that lock is held. It only covers idle system sleep — the display may still dim, and lid close or battery policy can still suspend.

See [Memory, Todos and Timers](Memory-Todos-and-Timers).

## Plan mode

Type `/plan` in the composer and send (or pick plan from the `/` popup — a built-in command shadows a same-named skill) to turn this conversation into a read-only planner; see [Tools overview](Tools-Overview) for the tool rules:

- **The switch**: type `/plan` again to turn it off; a flip affects the next turn only. While the mode is on the composer's status bar shows a `Plan` group and the notice line reports the flip.
- **Plan entry**: once a plan file exists, the new document row at the tail of the newest assistant message carries an **Open plan** button (`title`: `Plan · vN · L lines`). It stays after plan mode ends, so the finished plan can still be opened.
- **Review overlay**: a masked modal with a rich-text editor — the plan is shown as formatted text and edited in place (one-line toolbar: body text / H1–H3, bold / italic / strikethrough / inline code, bullets / numbering, quote, code block, rule, undo / redo); untouched blocks are saved back byte for byte, only what you changed is serialized. `Submit edit & feedback` sends your edit (a unified diff with line numbers) to the assistant as the next message, which rewrites the whole plan; `Start implementation` saves any pending edit, turns plan mode off and sends the go-ahead, so the assistant implements the plan with all tools again. Esc (or the backdrop) with unsaved edits asks once before discarding, and the two buttons wait while the conversation is still answering.
- **The rich-text editor renders more**: `[text](http(s)…)` links, `![alt](image)` images and `mermaid` fences all render — Ctrl/⌘-click a link opens it with the system browser (or file handler), a plain click just places the caret; images cover `data:image` and workspace picture paths, a picture that cannot be loaded shows its alt text and keeps its source; a mermaid block is drawn as a diagram with a `Source` / `Preview` toggle in its corner. The same editor is used by the plan review, the prompt editor and the titlebar Markdown editor.

## Research mode

Type `/research` in the composer and send (or pick research from the `/` popup) to put this conversation in research mode (mutually exclusive with plan mode — turning one on turns the other off): the assistant keeps all its normal tools plus one more, `research`, which writes the whole Markdown research report into `.data/research/<session id>.md` (previous version kept as `.bak.N`).

- **Report entry**: the **Open research report** button in the new document row at the tail of the newest assistant message opens the read-only report overlay (a masked modal modelled on the aisdkagents research report): header band (date · sources · read time + copy Markdown / print PDF / close), a sticky outline with scrollspy on the left and the report on the right — title + deck, key findings, KPI cards, bar charts, tables, callouts, numbered sources; `[n]` markers in the prose are chips that open a preview card and jump to the source entry or open the link.
- **Report dialect**: `# Title`, `> Deck`, `## Key findings` bullets with `[n]` citations, `##` sections (`kpi` / `bars` fenced blocks, GFM tables, `>` callouts), `## Sources` numbered `1. [Title](url) — site · date`. Anything outside the dialect still renders as plain Markdown.
- After the report is written the assistant answers with 3–5 bullets and waits; to revise, say so in the chat and it rewrites the whole report with `research`.

## Prompt ownership

Rabbit Chat Studio does not inject a default persona. `config.system_message` is your base prompt; the request only appends the minimum runtime guidance:

- OS information;
- explicit invocation syntax (`{tool:...}`, `{mcp:...}`, `{skill:...}`);
- available skills (name and description only; full instructions are loaded by `use_skill`);
- available sub-agents (only when orchestration is enabled);
- memory/timer/todo policy (when the corresponding tools are enabled);
- session summary and current todo list as dynamic context.

What you write is what the model sees as the base. The exact order is in [Prompts and Context](Prompts-and-Context).

## Common issues

| Symptom | Check |
| --- | --- |
| Send button is greyed out | Input is empty and there are no attachments, or a backup export is running |
| `@` popup shows "No file matches" | The popup only lists files the model could be shown (hidden and `.gitignore`-excluded paths are skipped) — type more of the path, or check the workspace |
| A `@` reference warns "cannot be sliced by lines" | Binary/image mentions attach the whole file; `#` line ranges only work on text files (a PDF's `#` counts pages) |
| A `@paper.pdf` mention fails | Encrypted or scanned PDFs cannot be converted; the message still sends, just without the attachment |
| Cannot pick images | Model has no **Vision** badge; fetch models again or switch models |
| No thinking-depth selector | Model is not matched as reasoning-capable, and no effort was saved for it |
| Old content remains after Stop | Stop only interrupts generation; already-generated content stays |
| A long answer stops early | It was truncated by the provider: the app continues once or twice, then reports it — raise **Max completion tokens** |
