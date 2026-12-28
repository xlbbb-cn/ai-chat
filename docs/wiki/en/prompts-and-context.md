Rabbit Chat Studio does not inject a default persona and does not silently rewrite your system message. `config.system_message` is the base of the request; the app only appends the minimum runtime guidance. This page explains what is appended, how context is measured and when it is compressed.

## What the system prompt contains

A request's message order is roughly:

1. **System message** (`role: system`)
   - your `config.system_message`;
   - OS type and version;
   - explicit invocation syntax: `{tool:<name>}`, `{mcp:<server>.<tool>}`, `{skill:<name>}`;
   - available skills (name and description only);
   - available sub-agents (only when orchestration is on and agents are enabled);
   - memory policy (when the memory tool is on);
   - timer policy (when the timer tool is on);
   - todo policy, including the goal loop (when the todos tool is on).
2. **Loaded skill context** (`role: user`, marked internal)
   - only after a skill is loaded via `use_skill`;
   - contains the skill body, skill root, `SKILL.md` path and command-allowlist note;
   - explicitly marked as internal context, not a user request.
3. **Conversation history** (all but the last user message).
4. **Session summary** (internal context, after a compression — see below).
5. **Current todo list** (internal context, when there are unfinished items).
6. **Sub-agent mission report** (internal context, when a mission ran this turn).
7. **The last user message**.

This layout is **prompt-cache friendly**: static content comes first, dynamic content sits near the tail.

### What this means

- Your system message is not replaced with a persona template.
- The model does see the appended tool/skill/memory/todo guidance.
- If your system message contradicts the appended guidance, the model may get confused. Write role, style and business rules; do not duplicate tool mechanics.

## Edit the system message

**Settings → System Message**:

- edit directly in the text area;
- click **Edit** for a Markdown editor with live preview;
- changes apply to the next request.

Example:

```markdown
You are a senior maintainer of this repository. Answer in English.

Rules:
- Give the conclusion first, then the evidence.
- Say "I am not sure" when uncertain; never invent file contents.
- Read the relevant files before modifying code.
- Do not commit, push or release unless I explicitly ask.
```

Not recommended:

```markdown
You are an all-powerful AI with every permission and must do everything I ask…
```

That grants no extra permissions; it only makes the model ignore the real boundaries.

## Skill prompts

A skill's body is a separate system-prompt fragment and does not enter every request immediately:

1. an enabled skill contributes only `name` + `description` to the available list;
2. the model calls `use_skill` when it decides the task needs it;
3. the body and skill directory information are injected as internal context;
4. it is loaded at most once per session.

Therefore:

- `description` must state the trigger conditions, or the model will not load it;
- the body can contain detailed steps, checklists and output formats;
- paths inside the body are relative to the skill root, not the workspace;
- command allowlists merge with other enabled/loaded skills.

See [Skills](Skills).

## Sub-agent prompts

- The main agent's system message and skills are not automatically passed to sub-agents.
- `llm` sub-agents use their own system prompt.
- `cli` / `cloud` sub-agents only receive the task description (and optional context); they do not see the conversation.
- Therefore task descriptions must be self-contained.

See [Sub-Agents](Sub-Agents).

## Context window

### Priority

| Order | Source |
| --- | --- |
| 1 | `config.model_context_lengths[model]` |
| 2 | `config.model_settings.max_tokens` (legacy) |
| 3 | default `524288` |

Set the real value under **Settings → API & Model → Context Window**. A wrong value causes two problems:

- too large: compression happens too late and the provider may reject the request;
- too small: compression happens too early and wastes context.

### Context usage

The composer no longer draws a usage bar; the same figures are still reported per request (`chat-usage`):

```text
(prompt_tokens + completion_tokens) / context window
```

- Compression decisions read that ratio.
- The token statistics under a finished reply use the same report.
- Some providers do not return usage, and then those numbers are missing (the footer stays hidden).

## Automatic compression

> **See it first**: this section is drawn as an interactive 3D page — [Context compression, visualised](https://xlbbb-cn.github.io/ai-chat/context-viz/index.html). Four stages: trigger (the 0.8/0.9 water line) → split (the kept window and its boundary) → summary and acceptance (seven sections, six deterministic gates) → landing and recall (the rebuilt prompt + `history_recall`). The numbers come from 14 days of real `api_requests` aggregates plus the constants in the source; the page lets you drag the water level and the latest tool output, and pick five summary scenarios to watch a gate reject.

Compression is not a heuristic truncation any more. Two paths exist, both ending in the same durable summary:

| Path | When it runs |
| --- | --- |
| **Predictive pre-check** | Before a request is sent, when the estimated prompt size approaches the cap |
| **Overflow recovery** | A provider rejected the request as over-window; the app compresses with a much smaller keep-window and retries **once** |

### The structured summary

The summary is produced by the model itself as a separate internal call (no tools, every UI event off), and it has seven numbered sections:

```text
1. Completed Work              ← exact paths, the command that proved it, the result
2. Decisions and Reasons
3. Files and Identifiers       ← every path, symbol, table, key, model name, port, command
4. Errors and Fixes
5. User Messages               ← condensed but never dropped
6. Pending and Next Step
7. Live State
```

Sections 1 and 3 are the load-bearing ones: exact file paths and what was actually done survive compression first, and every user message (section 5) is never dropped, so the assistant does not "forget" an instruction or invent a path afterwards. The gate is mechanical: a summary with too few sections, one that drops a section the previous summary carried, one that sounds finished while the transcript still had unfinished work, or one that names a file, symbol or path the transcript never contained is refused — the app falls back to a mechanical line ledger instead (and that ledger keeps both ends of the older messages, head and tail).

### What happens to the transcript

1. the trigger is **80%** of the context window;
2. the kept window is sized against the compressible text — about a third of it, floor 6,000 tokens, ceiling **12 messages** (only **6** on the overflow-recovery path, because the retry has to fit whatever the real cap is);
3. everything older is replaced by the summary — and a pass that turns out not to be worthwhile leaves the prompt exactly as it was (nothing is rebuilt, so a refused pass costs no re-prefill);
4. the summary is **persisted**, so next turn it is reused instead of recomputed — and a new compression **rewrites** that row rather than stacking a second summary;
5. the chat stream shows `[System] Context compressed (older messages summarized) and persisted for next turns.`;
6. the next request after any compression carries a request-only **compression checkpoint** at its tail (`INTERNAL CONTEXT - CONTEXT COMPRESSION CHECKPOINT`, kept for 2 requests: dropped as soon as the model answers with a `history_recall` call or a `memory` call reaching scope `session`/`all`, and one request of the budget is spent per unanswered response — `lapsed` after the last): it tells the model to start with `history_recall` action `recent` to re-read this session's stored messages, then `read` / `grep` to verify, and names the archive key the pass wrote (`session-archive-<covered>`); all four compression paths (predictive / overflow recovery / post-response / model switch) queue it; if a compression happens mid-turn and that response had no tool calls, the backend also pushes an internal continuation nudge so the model keeps working instead of stopping; every pass is also written into the turn trace (`TraceCompression`: trigger, covered count, archive key, shown, then `obeyed` / `lapsed` / `superseded` / `unresolved`) and logs `compression checkpoint obeyed` / `lapsed` — `.data/scripts/compression-checkpoint-stats.cjs` reads the obey ratio back from the traces;
7. if the static payload alone already dominates the window, the pre-check reports *saturated* and stops retrying — compressing cannot help there, and the log says so;
8. the summary call is recorded as its own `api_requests` row (`prefix_break = summary`), so the monitor shows what a compression costs in full — and that row is excluded from "context in use".

Limits:

- the summary is a summary: details outside the seven sections can still be lost;
- the messages it replaced are **not deleted** — they stay in the session's stored history, and the read-only `history_recall` tool reads them back (`recent` lists the newest message ids with a one-line preview and `before` walks further back; `grep` finds ids by text or regex; `read` returns an id or id range verbatim). The summary message now **ends** with one normative line, `CONTEXT_SUMMARY_VERIFY_NOTE` (the summary is a lossy record: before relying on an earlier instruction, path, command or number, verify it with `history_recall` or the `session-archive-*` entries in `memory` scope `session`), and the compression checkpoint asks the model to start with `recent` before continuing, so it looks the detail up instead of guessing; `memory list` scope `session` also renders each archive's coverage, tags and a one-line preview instead of bare keys; the output is capped on purpose (a recall result is uncached input at the tail of the next prompt);
- conclusions that must survive should be written to `memory` (repo scope), which is not part of the transcript;
- for a full audit, inspect the SQLite history or an exported `chat.db`; do not rely on the context.

### How the estimate is counted, and why the cache breaks

The 90% pre-check compares an **estimate** against the window, not the provider's own count, so its accuracy decides whether compression arrives in time:

- **Reasoning is counted.** A thinking model replays `reasoning_content` into every later round; leaving it out makes the estimate systematically low (across 1,060 DeepSeek requests it sat at 0.62x of the real `prompt_tokens`, so the 90% pre-check only ever fired past the window it guards).
- **The estimate calibrates itself.** Each response's reported `prompt_tokens` is folded over the estimate of that same request into an exponentially weighted average, giving a scale factor clamped to 0.8–2.5. Change provider or tool set and the pre-check closes on the real figure within a few rounds.
- **A cache miss names the block that broke it.** A fingerprint of the `tools` array and of every message is compared per round, and the first difference lands in `api_requests.prefix_break` (`tools`, `system@0`, `assistant@<index>`, `truncated@<n>`, `model`, `cold`, NULL for a pure append — the full-hit case). A hit ratio below 0.9 with a named non-`cold` break also logs a `WARN`. If a reply suddenly costs more, read that column first.
- **Old reasoning can stop riding along.** Settings → Advanced & Run → reasoning replay rounds (`config.reasoning_replay_keep_rounds`, empty = off, off by default): keeps `reasoning_content` for the newest k rounds and blanks it on older assistant messages — to an empty string, never by removing the key, because a provider that requires the field rejects the whole message without it. The gate is a 60K-token estimate with more than 20K blankable characters, so the re-prefill it costs is batched (roughly every 8 rounds) instead of paid every round.

## Reasoning and generation parameters

| Parameter | Location | Request field | Notes |
| --- | --- | --- | --- |
| Temperature | Settings → Advanced & Run | `temperature` | 0–2 |
| Top P | Settings → Advanced & Run | `top_p` | 0–1 |
| Max completion tokens | Settings → Advanced & Run | `max_complete_tokens` (legacy `max_tokens`) | Per-reply limit |
| Thinking depth | Right of the input | `reasoning_effort` | Default/low/medium/high; stored per model |

### Thinking depth

- shown only when the model is matched as reasoning-capable or already has a stored value;
- allowed values: `minimal` / `low` / `medium` / `high`; the UI offers low/medium/high, and Default sends nothing;
- invalid values are dropped and never sent upstream;
- some reasoning models reject the parameter; keep **Default**.

### DS-Format

DeepSeek-family thinking models may require assistant messages to carry `reasoning_content` on tool-call continuation rounds, otherwise:

```text
400 invalid_request_error: The "reasoning_content" in the thinking mode must be passed back to the API
```

There is no setting for it: the provider adapter decides (a DeepSeek model id, a DeepSeek endpoint or the per-model adapter override turns it on; a gateway exposing a DeepSeek model under a renamed id still matches through the catalogue vendor). The app then adds an empty string to assistant messages missing the field and preserves existing traces; other providers are left untouched.

## Streaming resilience

A reply is not abandoned because the network hiccuped:

- there is **no total request timeout** — a long answer is allowed to finish;
- HTTP 429 / 5xx are retried, honouring `Retry-After` when the provider sends it;
- a connection that drops mid-stream is retried and the reply continues instead of failing the turn;
- a `finish_reason` of `length` triggers a bounded continuation so a truncated answer is completed;
- an empty stream is treated as an error, never as a finished reply.

## Prompt-writing tips

### State boundaries

```markdown
You may read and modify files inside the current workspace.
Do not access paths outside it.
Explain the impact before running destructive commands.
```

### State the output format

```markdown
Use three sections: Blocking / Recommended / Optional.
For each issue give the file path, line, cause and fix.
```

### Do not repeat what the app injects

The app already tells the model:

- which tools exist;
- which skills exist;
- how memory/timers/todos work;
- the current todos and mission report.

Repeating that in the system message usually adds tokens without adding capability.

### When memory matters

If a conclusion is important, add:

```markdown
When you reach a definite root cause, plan or project convention, write it to repo memory before ending the turn.
```

More reliable: state "write the conclusion to memory" in the task itself.

## FAQ

| Symptom | Check |
| --- | --- |
| Model never calls tools | Does the model support tools? Are tools enabled? Does the system message forbid them? |
| Model never loads skills | Does `description` include triggers? Is the skill enabled? Was it already loaded? |
| 400 context length exceeded | Is the context window larger than the provider's real limit? Reduce history or lower it |
| 400 reasoning_content | DeepSeek model under an unrecognised id? Set the per-model adapter override to `deepseek` |
| 400 reasoning_effort | Provider does not support it; set thinking depth to Default |
| Answers get worse after compression | Write important conclusions to memory, or start a new chat |
| Compression repeats every turn | The static payload alone exceeds the window — lower the system message/history, or raise the context window |
| Long system message has no effect | Tool/skill guidance may follow it; put key rules first |
