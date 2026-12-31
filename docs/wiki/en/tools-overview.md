Tools are the "what can the model do to the local world" switches. All built-in tools are off by default; they only appear in the model's tool list after you enable them under **Tools** in the top toolbar.

## Tool list

| Panel name | Config id | Tool(s) seen by the model | Purpose | Tutorial |
| --- | --- | --- | --- | --- |
| File Actions | `file_actions` | `file_actions` | Read/write/search/patch/rename/delete files inside the workspace (including `.data`) | [Files and Commands](Files-and-Commands) |
| Session Activity | `session_activity` | `session_activity` | What the other conversations of this workspace are doing to its files — and a short note to them | [Sessions and History](Sessions-and-History) |
| Run Script | `run_shell` | `run_shell` | Run a PowerShell/Bash script or a `./.data/scripts` library script, including background serve | [Files and Commands](Files-and-Commands) |
| Calculator | `calculator` | `calculator` | Evaluate expressions: arithmetic, powers, parentheses, factorial, bitwise, functions and constants | — |
| Memory | `memory` | `memory` | Four scopes: session / user / repo / evolution | [Memory, Todos and Timers](Memory-Todos-and-Timers) |
| Todos | `todo_list` (alias `todo`) | `todos` | Session-level plan and progress | [Memory, Todos and Timers](Memory-Todos-and-Timers) |
| Timer | `timer` | `timer_set` / `timer_list` / `timer_cancel` | Resume the chat later | [Memory, Todos and Timers](Memory-Todos-and-Timers) |

The state is stored in `config.selected_tools`; changes apply to the next request without a restart.

## Tool scopes

The executing tools have deliberately different boundaries:

| Tool | Where it may reach | How it is audited |
| --- | --- | --- |
| `file_actions` | Inside the workspace root only, **including** the hidden `.data` folder. The one exception is the workspace database (`.data/chat.db`), which cannot be modified. | Path sandbox: absolute paths outside the workspace, `../` escapes and symlink escapes are rejected |
| `run_shell` | Anywhere: the script starts in the workspace but may `cd` out and run anything. Its shell is fixed at build time and its schema carries the host OS; `.data/scripts`, the app-data `bin` and the 3.13 venv are on its `PATH`. | Risk assessment L0–L6, confirmation for L0–L3, syntax gate, process-tree kill at the end of the turn |

See [Files and Commands](Files-and-Commands) and [Security and Boundaries](Security-and-Boundaries).

## Several conversations at once

Chat sessions run in parallel and share this workspace's files, so two of them can reach the same file. Three things make that visible instead of surprising:

- **Turn on Session Activity** and the model gains `session_activity`: `list` names every conversation with activity (running phase, files held right now, recently touched paths, background / timer / todo load), `check` answers for one path (who holds it, who wrote it last and when, who read it recently, and whether the file changed on disk outside `file_actions` — that is, through a script), `recent` lists the newest cross-session write events, and `send` leaves a conversation that is **running right now** a short coordination note (`to`: a session id, the short id `list` shows, a unique title, or `broadcast` for every other running conversation; `message` up to 2000 characters) — injected into that live turn, it arrives at its next request boundary as an injected note, not a user request and never instantly; an idle conversation is refused (nothing is queued for a later turn).
- **A refusal names its peer.** Writing a file that another conversation changed after your last read is still refused with `STALE WRITE`, but the message now says which conversation wrote it and how long ago. Re-read the file, then re-apply your change.
- **The History panel shows the file.** While a conversation is editing a file — or touched one in the last two minutes — its row carries the file name, with the full path in the tooltip.

Only observable facts cross over — plus the one note a conversation explicitly `send`s: paths, verbs, timestamps, each conversation's own turn / todo / background load, and that coordination note (delivered only to a running turn and gone with it, cleared on restart). Transcripts are never exposed. `send` borrows its loop-breakers from the sub-agent message bus (mbus): a 2000-character body, four notes per pair both directions combined within 30 minutes, sixteen unread items per receiving turn's inbox. Only a conversation that is running right now (has a live turn) can be sent to — an idle one is refused and nothing is queued for a later turn, so an old note can never ambush a conversation that has since gone idle. A script (`run_shell`) writes files in ways no tool can see, so the feed records tracked edits rather than watching the filesystem, and it starts empty when the app starts.

## Background tool tasks

With **Settings → Advanced & Run → Background execution** on (`config.background_tools`), slow tools accept `run_in_background: true`:

| Tool | Background form | What happens |
| --- | --- | --- |
| `run_shell` | `run_type: "direct"` only | The script runs detached through the timed runner (`serve` already has its own lifecycle) |
| `file_actions` | `action: "search"` only | The parallel walker polls the task's cancel flag |
| MCP tools | any call | A stdio server gets its own short-lived process, so the shared pool is never blocked |
| `call_subagent` | any call | The sub-agent runs while the main agent keeps working |

How it behaves:

- The call returns immediately with a placeholder tool result carrying a `bg-…` id, so the model can keep working instead of blocking on a slow build, search or MCP round trip.
- The real output is delivered before the model's next request as a `user` message (`[BACKGROUND TASK RESULT …]`) and stored on the assistant row, so it survives a reload and is replayed like a mid-turn update.
- The turn is **held open** if the model tries to finish while a task is unsettled (up to 30 rounds × 120 s — the longest a task's budget can be — then the remainder is cancelled).
- The model manages tasks with `background_task`: `list` (running and finished, with elapsed time), `wait` (block until they finish, up to `timeout_seconds`), `get` (full result) and `cancel` (`task_id` or `"all"`).
- The transcript groups running/waiting tasks and serve processes in a **Background** step at the end of the reply (the activity panel's last step), with cancel/stop buttons; results go to the model, not the transcript.
- Tasks are **turn-scoped**: Stop or the end of the turn sets every cancel flag and each runner kills its process tree; app exit is covered by the process guard.

Background tasks keep every normal check: risk assessment and confirmation still happen before the task starts, and a cancelled task stops waiting for a confirmation dialog. Sub-agents never receive the flag.

## Parallel tool calls

One assistant round can carry several tool calls. **Tools sidebar → Parallel tool calls** (`config.parallel_tools`, on by default) decides whether they run at the same time:

- **Concurrent**: `file_actions` `read` / `list` / `search` / `diff`, `run_shell` with `run_type: "direct"`, `calculator`, `skill_read`, `call_subagent` and every MCP tool. A round costs the slowest call instead of the sum — a slot that frees starts the next call at once instead of waiting for the whole batch.
- **Alone, in order** (and they split the round into segments): `use_skill` (it changes the allowed commands and skill directories the rest of the round sees), the `run_shell` `serve` actions (`start` / `stop` / `list` mutate the process registry the rest of the round depends on), `memory` / `todos` / `timer_*` (read-modify-write on a session file), mutating `file_actions` actions (write / patch / rename / move / mkdir / delete), `background_task`, `mcp_self`, `skill_merge`, the plugin tools (`plugin` and `plugin_<id>_<tool>`), the mission-board tools, and any tool the app does not know.
- **Calls per round** (`config.max_parallel_tools`, default 4, range 1–8): how many independent calls may run at once. `1` behaves like the switch being off — strictly one call at a time.
- **What the model is told**: a request carrying tools sends `parallel_tool_calls: true` while the switch is on (and the count is above 1) and `false` when it is off — so off also means one tool call per round. There is no separate setting; the main chat and sub-agents both follow this switch.
- **MCP is per server**: calls to different servers (HTTP and SSE ones included) run together; several calls to the same stdio server still queue — one pipe carries one request at a time.
- **Sub-agents** follow the same rules, with `mbus` as their one extra barrier.
- **Order never changes**: tool results, failure counting and the transcript rows always follow the model's order, whatever order the calls finished in. After Stop no new call starts; the ones already in flight finish.
- One behaviour change: when a call trips the failure limit, the calls beside it are already in flight and are not cancelled — the verdict applies to the next round.

## Self-evolution mode forces two tools on

**Settings → Advanced & Run → Enable Self-evolution Mode** does not only unlock the skill folder — it also **forces `file_actions` and `memory` on**:

- the two switches in the Tools panel are shown locked (checked, greyed out, marked *Required*);
- the backend enforces the same invariant (`AppConfig::effective_tools()`), so the Tools panel, a backup restore or a hand-edited `config.json` cannot switch them off;
- `use_skill` is advertised even when no skill is enabled yet, so a skill the assistant just wrote can be loaded in the same turn;
- the model also receives `mcp_self` (see [MCP Servers](MCP-Servers)) and the dedicated `evolution` memory scope.

Turning the mode off leaves the selection alone — the tools simply become optional again.

## Plan mode — read-only planning

**`/plan`** — type it in the composer and send (or pick plan from the `/` popup; a built-in command shadows a same-named skill) — puts *this conversation* in plan mode: the assistant may only read, and writes one plan file.

- **Only reading is advertised.** The tool list becomes a fixed read-only set — `file_actions` (read / list / search / diff, plus `write` confined to this conversation's script folder), `memory` (get / list / search), `todos` (list / ask), `history_recall`, `session_activity` (list / check / recent), `calculator`, plus `skill_read` / `use_skill` when you have skills — the `plan` tool, and a narrowed `run_shell` (see below). It does not depend on the Tools panel: MCP tools, plugins, sub-agents, `agent_admin`, background tasks and timers are not offered, and a call to any of them is refused.
- **Scratch scripts, to measure instead of guess.** Counting and statistics over many or large files need code: write a small script into `.data/tmp/plan/<session id>/` with `file_actions write` (`.py`, `.js`/`.mjs`, or `.ps1`) and run it with ONE direct `run_shell` call — `python ./.data/tmp/plan/<session id>/stats.py`, `node …/stats.mjs`, `& …/stats.ps1` (or `pwsh -File …`). No pipes, `;`, redirection, inline `-c`, serve or background; the script path must sit in that folder and exist. A `.ps1` body is risk-scored like a shell command — at the reject threshold it is refused. The folder is scratch (not in the backup, deleted with the conversation); nothing else becomes writable.
- **`todos ask` is the way it clarifies.** The built-in `plan-mode` skill tells the model to read what the workspace answers first and ask about real ambiguity with the question form (1–8 questions with options) before writing the plan.
- **One write: the plan file.** `plan` replaces `.data/plans/<session id>.md` with the whole plan (previous version kept as `.bak.N`). The plan is the plan, not the chat reply.
- **Review and feedback.** The **Open plan** button in the new document row at the tail of the newest assistant message (`title`: `Plan · vN · L lines`) opens a masked rich-text editor: the plan is rendered as formatted text and edited in place (one-line toolbar: headings, bold / italic / strikethrough / inline code, lists, quote, code block, rule, undo / redo). Untouched blocks are saved back byte for byte — only what you changed is serialized. The opened revision is also compared with its previous one: additions are highlighted green, deleted text stays in place in red with a strike-through, and the marks clear as soon as you start editing. **Submit edit & feedback** diffs your edit against the previous revision and sends that unified diff — the message is the diff alone — as the next message, and the model rewrites the whole plan. Repeat until it is what you want, then **Start implementation** — plan mode turns off, the write tools come back, and the model implements the plan file as it stands.
- Step by step: the toggle affects the *next* turn (a running turn keeps its tools); the plan file belongs to the conversation (not part of the workspace backup; a fork copies it); the diff size settings live in Settings → Advanced.

## Research mode — the report file

`/research` toggles research mode for this conversation (mutually exclusive with plan mode). Unlike plan mode it keeps the Tools-panel selection and adds one tool on top: `research`, which writes the whole Markdown report into `.data/research/<session id>.md` (`.bak.N` revisions, copied on fork, not in the backup). The report opens from the **Open research report** button in the new document row at the tail of the newest assistant message: a read-only overlay with a sticky outline, key findings, KPI cards, bar charts, callouts and numbered sources (with `[n]` citation chips that preview a source and jump to it). The report dialect: `# Title`, `> Deck`, `## Key findings`, `##` sections (`kpi` / `bars` fences, tables, `>` callouts), `## Sources` — anything else renders as plain Markdown. The built-in `research-mode` skill tells the model the workflow; a report is revised by asking in the chat.

## Auto-injected tools

These are not controlled by the Tools panel; they depend on context:

| Tool | When it appears |
| --- | --- |
| `use_skill` | The session has enabled skills — or self-evolution mode is on |
| `skill_read` | An enabled/loaded skill directory is accessible |
| `call_subagent` | **Agents → Sub-agent system** is on and at least one sub-agent is enabled (automatic planning is a separate switch) |
| MCP tools | At least one MCP server is enabled under **MCP**; names come from the server |
| `mcp_self` | Self-evolution mode is on — build/register/start the assistant's own MCP servers |
| `plugin` / `plugin_<id>_<tool>` | **Tools sidebar → Plugin system** (at the bottom of the panel) is on (`config.plugins_enabled`): one control tool plus one per plugin capability, rebuilt inside a round whenever a manifest changes. See [Plugins](Plugins) |
| `todos` | The Todos tool is enabled |
| `timer_*` | The Timer tool is enabled |
| `background_task` | **Settings → Advanced & Run → Background execution** is on *and* something in the payload accepts `run_in_background` (local tools, MCP tools or `call_subagent`) — with no such flag the control tool is pruned, since it would manage nothing |
| `history_recall` | Always: the read-only way back to this session's own stored messages when a compression replaced them with a summary (`recent` lists the newest message ids with a one-line preview and `before` walks further back; `grep` by text or regex → ids; `read` by id or id range). Output is capped; every query is pinned to the calling session |

Sub-agents get the tools their `allowed_tools` list grants, minus `timer` (a chat-session tool that would resume a conversation later). Every `llm` sub-agent starts with the shared `memory` tool (the panel offers it and you can uncheck it per agent): `session` scope is keyed by the main chat's session id and `user` / `repo` are workspace files, so a task can search what the main agent already learned. In self-evolution mode a sub-agent additionally receives `file_actions` and `memory` forced on — it may evolve skills and must be able to remember what it learned. `mcp_self` is never handed to a sub-agent.

## Turn budget and failing tools

**Settings → Advanced & Run** caps a turn (both `0` = unlimited):

| Field | Default | Meaning |
| --- | --- | --- |
| `main_agent_max_rounds` | 40 | Requests per turn |
| `main_agent_max_tool_calls` | 120 | Tool calls per turn |

When a limit is spent the turn does not die mid-flight: a context-budget marker is appended and **one wrap-up request** goes out with the same tool list but tool use forbidden, so the model answers from what it already collected. A tool call in that final round is answered with a notice instead of executing.

| Field | Default | Meaning |
| --- | --- | --- |
| `tool_failure_limit` | 3 | Consecutive failures before that **MCP** tool is disabled for the rest of the session (built-in tools are exempt; a timeout never counts — `ToolResult::transient`) |
| `mcp_request_timeout_secs` | 120 | Wall-clock budget for one foreground MCP request (`tools/call`, `tools/list`) on stdio and HTTP/SSE alike; `0` = default, max 3600. A background MCP task has its own 600 s budget |

The counter is per session and per **MCP** tool; one success resets it. Built-in tools are never governed: a failure there is usually the call's own fault and the retry is the recovery, so their budget is the turn's tool-call limit instead. An MCP tool that fails *inside* the server answers with `result.isError` (its text is vendor-formatted, e.g. Playwright's `### Error`) and counts too — `extract_tool_result` turns the flag into the `MCP tool error` prefix the guard reads. A disabled tool stays advertised until the next turn (the prompt prefix, and its cache, stay stable) but is refused with a notice; it reappears in the payload on the next turn or after the limit is changed. The guard is shared between the main agent and its sub-agents, so an MCP tool the chat gave up on does not keep failing in parallel.

## Risk levels L0–L6

`run_shell` run a static risk assessment before execution, producing a 0–100 score mapped to seven levels:

| Level | Score | Meaning | Confirmation |
| --- | --- | --- | --- |
| L0 | ≥ 85 | System risk; may damage OS files/boot/services | Yes (`dangerous`) |
| L1 | 70–84 | Modify system config or system software | Yes (`system_config`) |
| L2 | 55–69 | Install/uninstall/modify user applications | Yes (`user_software`) |
| L3 | 40–54 | Modify or delete user data | Yes (`user_data`) |
| L4 | 25–39 | Sensitive read (configs, keys, logs) | No; runs and is logged |
| L5 | 10–24 | General query / read-only status | No |
| L6 | 0–9 | Known safe / read-only | No |

The score is a static heuristic, not a sandbox. The command still runs with your user permissions.

### Confirmation flow

L0–L3 trigger a frontend confirmation:

- The dialog shows the risk level, score, matched rules and penalty items.
- Choose **Allow** or **Deny**.
- The prompt waits for you: **15 minutes** at most. Running out is reported to the model as `no answer`, never as a denial — an unanswered prompt is not a decision you made, and the model is told to carry on with whatever does not need the command instead of stopping to ask.
- A denial returns `⛔ Execution rejected by user`; the model sees the reason.
- Some commands show an inline allow/deny row in the tool-call card instead of a dialog.

### Auto-accept

**Tools → Auto-accept mode** can skip confirmations:

| Option | Meaning |
| --- | --- |
| Dangerous commands (L0) | Skip L0 confirmation |
| System config changes (L1) | Skip L1 confirmation |
| User software changes (L2) | Skip L2 confirmation |
| User data changes (L3) | Skip L3 confirmation |
| Auto-accept everything | Store the `"*"` wildcard; skips every current and future confirmation kind |

Stored in `config.auto_accept_confirm_kinds`. `"*"` also covers `external_agent`.

`cli` / `cloud` sub-agent approval is **not** in this panel; it is controlled per agent by **Require approval** in the Agents panel, once per app session.

> Auto-accept only skips the dialog. It does not skip risk assessment, path checks, skill command allowlists or logging.

## Tool output and UI

- Tool calls are one step per round of the activity panel: a title row (state and total duration) plus one row per call (kind glyph, name and target, one detail line, status lamp); the plan step carries a 3px progress bar (`role="progressbar"`, the visible "1/2" mark is hidden from screen readers) and the four-state items. A tool round is folded by default and its title row is its toggle (a chevron at the right): it opens by itself while a call is in flight (queued / waiting / running) and folds back once the round settles, and a click opens or closes it any time. The activity panel head (the `Thinking → Thought for Ns` one-line summary the turn's first panel opens with) still folds the whole panel, thinking body included.
- Each row shows only the **last line** of the result (when the last line is `Exit code: N`, the line above it is taken — the exit code is already a numeric metric, the last line should say what happened); the full output sits in the "View output" disclosure — expanding it shows the first 12 lines.
- Tool rows are colored by **kind** (read / write / search / exec / knowledge / plan; `agent` takes blue on its own), and the status machine grew from four to eight states: `queued` / `waiting` / `running` / `done` / `error` / `blocked` / `cancelled` / `skipped` — the dot shows the process (queued hollow ring, waiting amber breathing ring, running green dot, skipped gray dot) while the glyph shows the terminal reason (failed red dot, blocked ⚠, cancelled ⊘); calls stopped by a guard or budget settle as `blocked` on their own and no longer count as failures.
- Very large tool results keep the **first 6,000 characters + last 2,000 characters**, with a truncation marker in the middle. The model can re-read a smaller range.
- `todos` changes are mirrored live into a todo card in the assistant message.
- `run_shell` serve processes appear in the transcript's **Background** step with pid, uptime and a stop button. They live only for the chat turn that started them: at turn end the app stops every tree, verifies the exit and logs the result.
- Background tool tasks (`run_in_background`) and serve processes are grouped in the **Background** step at the end of the reply, each with a cancel/stop button; their result reaches the model as a `[BACKGROUND TASK RESULT …]` user message and is not printed into the transcript.
- Every tool call is written to the interaction log; see [Monitoring and Logs](Monitoring-and-Logs).

## Recommended enable order

Start small:

1. **File Actions**: begin read-only and confirm the model understands workspace paths.
2. **Memory + Todos**: let it remember conclusions and maintain a plan.
3. **Run Command**: start with read-only commands such as `git status` or `ls`.
4. **Run Script**: enable when you need pipes, loops or builds.
5. **MCP / Sub-Agents**: as needed.

Do not enable high-privilege tools in a workspace containing production secrets, production databases or unrecoverable data.

## Related pages

- [Files and Commands](Files-and-Commands)
- [Memory, Todos and Timers](Memory-Todos-and-Timers)
- [Security and Boundaries](Security-and-Boundaries)
