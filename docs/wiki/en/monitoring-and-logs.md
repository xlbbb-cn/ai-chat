Rabbit Chat Studio records model requests and tool calls locally, so you can answer "why did the model say that" and "what did the tool actually do". There are three surfaces: the Interaction Monitor, the Agent Mission Monitor and diagnostic logs.

## Interaction Monitor

Open **Settings → Debug → Interaction Monitor**.

> The entry appears when a chat session exists; it queries the current `session_id`.

### UI

The panel follows the light/dark theme and the active palette like every other surface. The left side is the interaction list; the right side shows details, and the bottom third is a **session report** over the current session.

List items show:

- interaction type badge;
- actor (model name, tool name, MCP server);
- action name;
- timestamp;
- error message (if any);
- output preview.

Details show:

| Field | Description |
| --- | --- |
| Type | `llm_api` / `llm_error` / `tool_output` / `mcp_call` / `mcp_response`, etc. |
| Actor | Model or tool |
| Action | e.g. `chat_completion`, `memory`, `read_file` |
| Timestamp | Local time |
| Duration | Milliseconds |
| Error | Failure reason |
| Input | Request body / tool arguments, JSON-formatted |
| Output | Response / tool result |
| Metadata | Extra information |

The **session report** aggregates the current session in SQL (`get_session_stats` over `api_requests` + `interaction_log`): total tokens, cache hit/miss with the weighted hit rate, the share of the context window in use, request count, thinking time per round, tool traffic and the busiest tools. The context window is looked up from the newest request's model and shows a dash when unknown; a round without thinking stores `NULL` for its reasoning time, so averages are not diluted by fake 0 ms rounds.

Top controls:

- **Auto-refresh**: every 2 seconds;
- **Compact after deleting a chat**: with this on, deleting one session does the same thing automatically.

**Clear logs** and **Compact database** are **not** in the monitor — the monitor is a read-only observation window, and these two heavy operations live in **Settings → Debug** (since v3.13.1):

- **Clear logs**: delete **all** rows from `api_requests` and `interaction_log` (not filtered by session); chat history is untouched;
- **Compact database**: apply the retention window, cut oversized log rows down to the payload budget, move the transcript's inline image payloads into `.data/attachments/`, then `VACUUM` to reclaim disk space. It refuses while a conversation is still running: the rewrite locks the whole file for seconds, while a running turn's transcript is written by the interface only *after* the turn ends — that write would lose the lock and the turn with it; both buttons are disabled while a request is in flight, and the running one is veiled with a mask and a spinner.

### What is logged

| Type | Trigger |
| --- | --- |
| `llm_api` | Each successful Chat Completions request; full request body, response content, duration |
| `llm_error` | Failed request; error and duration (request body is not duplicated) |
| `tool_output` | Built-in tool result |
| `mcp_call` | MCP tool invocation |
| `mcp_response` | MCP tool result |

`api_requests` also stores a metrics row: model, finish_reason, prompt/completion tokens, duration, reasoning time (`reasoning_ms`, the first delta after streamed reasoning) and time to first token (`first_token_ms`), plus error. The Interaction Monitor mainly displays `interaction_log`; a log row can read "· thinking 3.6s" from those columns.

### Retention

**Settings → Debug → Log retention days**:

- default 90 days;
- `0` = keep forever;
- on startup, rows older than the window are deleted from `api_requests` / `interaction_log`;
- **Compact database** applies the policy again and runs `VACUUM`;
- **chat history `history` is never pruned automatically**.

The launch pass itself (attachment scan, `PRAGMA quick_check`, the archive
backfill, the retention purge) **runs on its own database connection**, so the
window's `Mutex<Connection>` stays empty for the whole of it; and every command
that locks it (the 16 reads in `ipc/history.rs`, `get_session_model`,
`list_session_activity`, the two mission-board ones) now runs on the
**blocking pool** instead of the UI thread. A slow pass therefore cannot get
the window painted as "not responding" — before, those synchronous commands
queued on the main thread behind the lock, and five seconds without pumping a
message was exactly what happened.

`log_payload_retention_days` (default 14, `0` keeps the text forever) is a
second, shorter window and it works on *text* only: past it a row keeps its
counts, token totals, duration, tool name and the fingerprint of its payload in
`metadata`, while `input_data` / `output_data` and the deflated copy beside them
are emptied. That purge runs on **every** launch — it is a bounded rewrite, not
a `VACUUM` — so a database that never reaches the compaction threshold, or one
whose launch keeps finding a running turn, still honours the window; the freed
space comes back with the next **Compact database**.

### Payload budget

`log_payload_max_kb` in `config.json` (default 32, `0` disables it) caps **one** log payload: the head (3/4) and the tail (1/4) are kept, the middle is replaced by a one-line note, and the real character count plus a fingerprint move into that row's `metadata.payload`. The monitor detail view says when a payload was capped.

A prompt row does **not** keep its whole prompt. A round appends to the round before it — the system prompt and the history are byte identical from one round to the next, which is exactly why a provider's prefix cache can hit — so a row stores only the text the previous round's prompt did not already have, with `interaction_log.prompt_base` pointing at that previous row. The detail view walks the chain back to its anchor and puts the prompt together, so a row still reads as the full prompt; the Monitor list shows the increment the round added. That removes most of the table's bytes: the duplication grows with every round, the unique part does not. A chain stops after 24 rounds and the next row becomes a new anchor, so reading never walks further, and a changed prefix (a skill block, a new summary) starts a new chain instead of appending to text that no longer matches. Rows written by an earlier version keep their whole prompt (`prompt_base` is NULL) and read back unchanged; the startup maintenance pass rewrites them into the same shape, so **Compact database** shrinks an existing `chat.db` too, and the following `VACUUM` returns the space. The request itself is rebuilt from `history` and never reads this table, so neither the budget nor the chain changes what the model sees or what the provider caches. A row whose payload is still large after that is also deflated: `input_data` / `output_data` keep a readable head (which is what the Monitor list previews), the whole text moves into `input_packed` / `output_packed` beside the row, and the detail view inflates it again. Measured on a 516 MB `chat.db`, the two passes took `interaction_log` from 430 MB of payload to 64 MB and the file to 166 MB. It stays compatible in both directions: a row without a blob (everything an older version wrote) reads exactly as it always did, and a reader that does not know the blob still shows the head instead of failing. The transcript gets the same treatment without the budget: `history.reasoning_content` and `history.tool_calls` are what make an assistant row big, so `pack_history_payloads` deflates them into `reasoning_packed` / `tool_calls_packed` and leaves a readable head in the column. A transcript *is* the conversation, so unlike the log it is never truncated - only compressed - and `history_record_from_row` inflates it before the UI sees it, which means the request the UI rebuilds is unchanged. Measured on the same `chat.db`, the three passes plus the payload window took it from 516 MB to 112 MB.


### Privacy

`llm_api` input includes the full request body: system prompt, conversation, attachment text and tool results may all be there. Request bodies are the main driver of `chat.db` growth and may contain secrets or business data. Compact/clear logs before sharing `chat.db` or an export.

## Agent Mission Monitor

Open the **Sub Agents** panel and press **Missions** in its footer, right of **New Agent**.

It shows the current session's mission records:

| Field | Description |
| --- | --- |
| Mission | Root task description |
| Agent | Agent that executed it |
| Status | `running` / `completed` / `stopped`, etc. |
| Created/updated | Database timestamps |
| Context | Root task context |
| Active tasks | Each task's id, name, description, status |
| Deliverables | Files the finished mission left in the exchange area |
| Episodic summary | Summary saved during execution |
| Final report | Report written by `mark_mission_accomplished` |

Refreshes every 2 seconds, can be refreshed manually, and has a **Deliverables folder** button that opens `<workspace>/.data/deliver/<session-id>` — the sub-agent deliverable exchange area — for manual cleanup.

Tables:

- `agent_missions`
- `agent_tasks`

See [Sub-Agents](Sub-Agents).

## MCP diagnostic logs

**MCP** panel → **Logs** on a server:

- in-memory ring buffer; cleared on restart;
- records save, start, `initialize`, `tools/list`, `tools/call` and errors;
- refreshes every 1.5 seconds;
- can be refreshed or cleared;
- testing opens the log automatically.

This is the first place to look when MCP fails: `npx` download, PATH, auth and protocol handshake errors all appear here.

## `app-<date>.log`

Location (`app-<YYYY-MM-DD>.log`, one file per local day):

| Platform | Path |
| --- | --- |
| Windows | `%APPDATA%\com.leonard.aichat\app-<date>.log` |
| macOS | `~/Library/Application Support/com.leonard.aichat/app-<date>.log` |
| Linux | `~/.local/share/com.leonard.aichat/app-<date>.log` |

Notes:

- Under the Microsoft Store (MSIX) build, Windows redirects this path to `%LOCALAPPDATA%\Packages\XLBBB.RabbitChatStudio\LocalCache\Roaming\com.leonard.aichat\app-<date>.log`.
- Only **debug builds** (`cargo` / `tauri dev`) write it; release builds disable it by default.
- **Settings → Debug → Log output** selects file vs terminal (`println`); debug builds only.
- It contains startup, config apply, workspace switch, MCP start, auto-accept, context compression, goal-loop continuations and request success/failure.
- Every line carries a process tag (`[primary-<pid>]` / `[shadow-<pid>]`), so several app windows (multi-instance) writing the same file stay attributable.
- The date is resolved per log line, so a window running across midnight starts the next day's file automatically.
- Old files are swept at startup by the same **log retention days** setting that prunes the database log rows (`0` keeps them forever). The legacy `app.log` is no longer written and is left in place.

## Debugging workflows

### The model's answer is wrong

1. Interaction Monitor → latest `llm_api`;
2. inspect the system message and history in **Input**: system prompt, skills, todos;
3. check finish_reason, tokens and duration;
4. for `llm_error`, read the error and HTTP status.

### A tool did not run

1. Is there a `tool_output` entry?
2. None: the model did not call a tool. Check the tool toggle and whether the model supports tools.
3. Present but wrong: inspect the tool input/output, paths, arguments and permissions.
4. Stuck: is a confirmation dialog waiting? An unanswered L0–L3 prompt ends after 15 minutes — `approval … reached the 900s ceiling with no answer` in app.log — and the tool result says no answer came, not that the user refused.

### MCP tool unavailable

1. MCP panel → Logs;
2. check whether `initialize` and `tools/list` succeeded;
3. check command/PATH/URL/token;
4. run **Test connection**.

### Sub-agent failed

1. Agent Mission Monitor: mission status and task errors;
2. Interaction Monitor: the sub-agent's tool calls;
3. CLI: process output and timeout; cloud: HTTP error and polling status.

## FAQ

| Symptom | Explanation |
| --- | --- |
| Monitor is empty | No interactions in this session, or logs were cleared |
| Disk usage did not shrink after clearing | Deleting rows does not shrink the file; run **Compact database** (or tick "Compact after deleting a chat" in the monitor so a session delete does it) |
| The file is still large | Check `log_payload_max_kb` (it decides how much of each round is kept); a round only adds what it appended, big payloads are deflated, and **Compact database** rewrites rows written by older versions |
| Compaction is slow | `VACUUM` on a large database takes time; do not click repeatedly |
| Release build has no `app-<date>.log` | By design; use the Interaction Monitor and MCP logs |
| Logs contain secrets | Request bodies include prompts and tool results; clean before exporting/sharing |
| Mission monitor has no missions | No sub-agent ran in this session, or orchestration fell back |
