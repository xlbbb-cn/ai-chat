These three tools let the agent continue beyond a single turn: remember conclusions, maintain a plan and wait for slow work. Each is toggled separately under **Tools**.

## Memory (`memory`)

> **See it first**: this section, together with self-evolution, is drawn as an interactive 3D page — [Memory and self-evolution, visualised](https://xlbbb-cn.github.io/ai-chat/memory-viz/index.html). Four stages: turn loop → store → recall scoring → maintenance pass; the numbers come from the workspace's real memory store, and you can type a query to watch the hint line being scored and trimmed to its 200-character budget.

### Scopes

| Scope | Storage | Lifetime | Good for |
| --- | --- | --- | --- |
| `session` | `<workspace>/.data/memory/session/<session>.json` | Current session; persisted per workspace, survives an app restart | Task context, in-progress notes, the compression archives (`session-archive-*`) |
| `user` | `<workspace>/.data/memory/user/<key>.md` | Across sessions, per workspace | User preferences, general insights |
| `repo` | `<workspace>/.data/memory/repo/<key>.md` | Across sessions, per workspace | Codebase conventions, build commands, project facts |
| `evolution` | `<workspace>/.data/memory/evolution/<key>.md` | Across sessions, per workspace | Verified, reusable facts — see below |

> `user` is "user-level" but still stored inside the current workspace's `.data`. It does **not** cross workspaces. Switching workspaces switches memory.

> `memory list` renders each `session` entry on one line: its key, the archive's coverage (`session-archive-<n>` → `covers N message(s)`), tags and a one-line preview of the content (at most 140 characters); archives come first ordered by coverage, the rest by key — no longer a bare key list.

### The `evolution` scope (self-evolution mode)

The fourth scope exists **only while self-evolution mode is on**. It is the assistant's own long-term notebook for facts it has *verified* and that must survive across sessions:

- the **runtime environment** — which interpreter is the default one (`python` vs `python3`), the package manager, the shell, the path to a project interpreter;
- the **correct way to operate a tool** — how to drive the browser, how to run the project's tests, the exact command that works;
- the **file locations you use often** — important paths, output directories, config files.

Two things make it more than a folder:

1. **The prompt points at it, not preloads it.** The system prompt only tells the assistant to search this scope when a problem needs earlier experience; the model queries it on demand with `memory list` / `get` / `search`.
2. **Automatic conclusion recording** goes here instead of `repo` while the mode is on.

The scope is rejected when the mode is off:

```text
Error: the 'evolution' memory scope is only available while self-evolution mode is on.
```

#### Ranking and the budget

Entries are not listed alphabetically. Each one carries YAML front matter (`key`, `title`, `kind`, `tags`, `importance`, `confidence`, `evidence`, `uses`, `pinned`, `source`, timestamps) and is scored by:

```text
2 × importance + confidence + 1.5 × ln(1 + evidence) + 1.2 × ln(1 + uses) + 3 × e^(−age/30)
```

`pinned` (or `importance ≥ 5`) floats an entry above everything else. That ranking is what `list` returns and what the Memory panel uses to mark top-tier entries. `memory search` orders differently — **relevance first, then experience**: every credible hit (a key or tag match, or two keywords) comes before every single stray body word, however recent; among credible hits the TF-IDF score, the phrase flag, the hit tier and the coverage decide; and what is still tied is settled by this experience score, with `updated_at` only breaking a tie between equally experienced entries. A fact confirmed many times therefore keeps its place against a note written a minute ago that matches equally well, and a fresh note with one body word no longer jumps to the top. `user` / `repo` notes follow the same chain without the experience term (a free-text note has no `uses`): evidence, then the file clock.

Re-adding an existing key is an **upsert** (`evidence += 1`), a similar title merges into the existing entry, and identical bodies are collapsed at read time. Legacy files (`# key` + free text) are upgraded lazily; the prompt builder never writes.

Inspect the result in **Settings → Debug → Memory** (the row only appears while the mode is on): it shows the same ranking and marks the top tier.

#### Consolidating memory into a skill

When the notebook grows, `memory action="consolidate"` folds a hot cluster into one skill:

| Phase | What it does |
| --- | --- |
| `plan` | Clusters the ranked entries by tags, title tokens and kind; reports the blocks that occupy ≥20% of the budget and have at least 4 entries, with the keys and a suggested skill name |
| `apply` | Takes `keys` + the full `skill_md`: validates the name, parses the skill, verifies every key is covered, writes the skill (with `.bak.n`), enables it in `skills.status`, and moves the entries to `<workspace>/.data/memory/evolution/archive/<skill>/` |
| `restore` | Moves a `skill`'s archived entries back into the active notebook |
| `list` | Lists the archives and their entry counts |

`apply` is a single transaction in that order. The archive is excluded from `list` and `search`, while `memory get` still resolves an archived key. A consolidated skill is enabled automatically so its one-line description reaches the prompt; its body is loaded on demand with `use_skill`.

### The memory hint on a request

The model does not read the whole memory area up front. Every **new user message** carries one very short hint, assembled by the app while it builds the request (the whole block including the header is ≤200 characters; each title is capped at 48):

```text
MEMORY (matched, verify before relying): build-tag-first · python-default
```

- **Only titles are rendered**, never bodies — a title is the pointer, the payload is fetched with `memory search` / `get`. The keys it placed are logged in the request log (titles are not), so the placement can be traced.
- **Three hit tiers**: the title (the entry key's own words) beats a tag, which beats a word buried in the body; a body-only match needs two distinct keywords to count at all. Words are segmented (jieba for CJK), English is stemmed, stopwords and single-character CJK tokens are dropped (they match everything). When a message has more than 32 keywords the *rarest* ones keep the slots.
- **Ranking — evidence first**: hit tier → how much of the query it covers → whether the words appear in order → `confidence` → confirmed over auto → `importance` → a denser (shorter) title → key. Trust settles ties; it does not decide on its own. `user` / `repo` `.md` notes carry no trust metadata of their own, so they enter as a neutral c3/i3.
- **A follow-up inherits its topic**: a message with fewer than two keywords of its own ("继续", "把它改一下") is matched together with up to three earlier user messages, so a run of short replies does not lose the thread. A substantive question keeps its own keywords.
- **Aliases reach a note**: an entry's `aliases` (and a note's `aliases: a, b` line) match like tags — weaker than the key, and the way a Chinese message finds an English-named note. An evolution entry also inherits, on write, the tag of every topic its *name* states (e.g. a title saying "recall" gets the `recall` tag, which `召回` meets).
- **Scopes**: `user` and `repo` always participate; `evolution` is included only while self-evolution mode is on, and entries at `confidence ≤ 2` plus the nap's progress note are skipped there (a fact that must be re-verified is not worth the budget). `session` never participates — that is this turn's workbench.
- A repeated title keeps the better-evidenced entry; when the budget cuts entries off, the header adds `, +N more` so the model knows it is a sample, not the whole memory.
- It runs on the request path and is **read-only**: no migration, no `uses` bump, no `confidence` change (otherwise an entry would rank itself up merely by being mentioned).
- On `memory search`, `uses` is bumped only for the matches the reply actually lists (at most 12 credible ones), not for every credible hit a broad query found.
- Turn it off with **Settings → Advanced & Run → Attach a memory hint to user input** (`config.memory_hint`, default on). The hint exists only in the request sent to the model; the stored message remains exactly what the user typed.

#### The second recall: a step note inside a long tool loop

The turn-start hint frozen into the user message never changes during the turn — in a long tool loop it still states the original instruction, while the step that is stuck has long since moved to another topic. So after each tool round the app ranks again on **the tool name + the failing line + the titles of the open todos**, and attaches the result as a **request-only tail system note** (`CONTEXT_MEMORY_STEP_MARKER`):

- name and tag hits only, keys already placed this turn skipped, the same 200-character budget — it is a supplement, not a second full hint;
- it never enters `all_messages`, is never stored in the history, and is **not part of `prompt_shape`**: the next round's messages take that slot, and the note sits behind every cached byte — left in the fingerprint it would report a `prefix_break` on *every* tool round that the provider never saw;
- a regression fixture of four real episodes (`memory_long_horizon_fixture`) turns this into a number: 0/4 recovered with the turn-start hint alone, 4/4 with the step note.

#### The write gate and the per-turn trace

An automatic `evolution` write passes a gate first (`tools/memory/gate.rs`): up to 8 curated anchors (non-auto, `confidence ≥ 4`) hold the rendered block in the same ranking order, and a candidate that would push any of them out of the budget is refused and the anchor is named — low-trust writes, confirmations that change nothing, and the anchors themselves are exempt. Every turn also leaves a trace in `<workspace>/.data/evolution/trace/` (the newest 100 are kept): which keys were placed, what each step ran, which step failed (the failing line as it was), how the turn ended, and every compression pass in `compressions` (trigger, covered count, archive key, checkpoint `shown` and its fate `obeyed` / `lapsed` / `superseded` / `unresolved` — `.data/scripts/compression-checkpoint-stats.cjs` reports the obey ratio from these); summaries only, never tool output. A turn that failed somewhere, or that closed by declaring `[goal:DONE]`, is also queued in `<workspace>/.data/evolution/review-queue.jsonl`; the maintenance inventory reads that queue first and a completed pass clears it (the empty-state face shows the pending count). Each turn also adds one to `trace_hits` (and `trace_failed_hits` when the turn failed somewhere) on the entries it was shown — cumulative front-matter counters, so the signal outlives the 100-trace window; the memory panel shows them.

### Trust calibration (`evolution`)

A retrieved fact is a **claim**, not the truth. That is why this scope carries calibration rules:

| How you write it | Effect on `confidence` |
| --- | --- |
| A plain re-add of the same key (`memory add`) | +1, capped at 5; `evidence` rises by one too (the "the result matched" confirmation) |
| An explicit `confidence: 1–5` | Overwrites the stored value — the only manual way to lower trust; `importance` is different and always keeps its `max` |
| `conflict: true` + an optional `note` | Drops it straight to **1**, `contradictions` +1, `last_conflict` keeps that sentence, and the body can be rewritten in the same call with `content` |

So the moment the real environment contradicts an entry, rewrite that same entry instead of leaving a known-wrong sentence ranked on top; an entry at `confidence ≤ 2` or one with recorded conflicts is re-verified against the environment before you rely on it. The self-evolution "nap" merges duplicate entries, quiets `session` noise and leaves a resume note for unfinished work so the next pass continues instead of starting over.

### Actions

| Action | Parameters | Description |
| --- | --- | --- |
| `add` | `key`, `content`, optional `tags`, `importance`, `title` | Add or overwrite the entry with the same key (upsert bumps `evidence`) |
| `get` | `key` | Read by key (also resolves archived entries) |
| `list` | — | List entries in the scope, ranked |
| `search` | `query` | Search keys and content |
| `delete` | `key` | Delete an entry |
| `consolidate` | `phase` (`plan` / `apply` / `restore` / `list`), `keys`, `skill_md`, `skill` | Fold evolution entries into a skill archive — self-evolution mode only |

`scope: "all"` runs `get` / `list` / `search` across all scopes and returns a merged view; `add` and `delete` **must** use a concrete scope.

### Automatic conclusion recording

When the memory tool is enabled, the backend also checks the final answer at the end of each turn. If it contains clear conclusion markers (e.g. "the root cause", "the fix is", "we decided", or Chinese equivalents) and the model did not call `memory` itself, the app distils the answer (first sentence plus up to three bullets, ≤320 characters) and writes it to a file-backed scope:

```text
<workspace>/.data/memory/repo/conclusion-<session>-<timestamp>.md      ← normal mode
<workspace>/.data/memory/evolution/conclusion-<session>-<timestamp>.md ← self-evolution mode
```

It records a summary, not the whole answer, and caps the number of `source: auto` entries — so the notebook does not grow with every turn. Review it with `memory list scope="repo"` and delete stale entries.

### Memory files and file_actions

Memory files live in `<workspace>/.data/memory/`, which is inside the workspace — so `file_actions` can read and write them like any other file. Prefer the `memory` tool anyway: it keeps the key → file mapping, the tags and the merged listing consistent. The one thing `file_actions` must never touch is `.data/chat.db`.

### Examples

```text
memory add scope="user" key="response-style" content="The user prefers concise Chinese answers: conclusion first, then reasons."
memory add scope="repo" key="build" content="Frontend check: npx tsc --noEmit && npx vite build. Rust: cargo check."
memory add scope="evolution" key="python-default" content="The default interpreter on this machine is `python` (3.12), not `python3`."
memory search scope="all" query="build"
```

## Todos (`todos`)

### Scope

Todos are **session-scoped**:

```text
<workspace>/.data/todos/<session_id>/
  .active                 current list id
  lists/<list_id>.json    list contents
```

The main agent and parallel sub-agents in the same session share one list. A new chat gets a new `session_id`, so it does not inherit the old list.

### Actions

| Action | Parameters | Description |
| --- | --- | --- |
| `list` | — | Return the current list, item ids and statuses |
| `add` | `title`, optional `description`, optional `parent_id` | Append an item, initially `pending`; with `parent_id` (an existing item's id, exact or unambiguous prefix) it is a subtask, rendered indented under its parent (one level deep) |
| `update_status` | `todo_id`, `status` | `pending` → `in_progress` → `completed` / `cancelled` |
| `clear_completed` | — | Remove completed items |
| `archive` | optional `new_title` | Archive the current list and start a new one (default title `Working plan`) |
| `ask` | `questions` (1–8), optional `topic` | Open an interactive question form above the input and block until the user answers |

### Question form (`ask`)

When a decision needs the user's choice — an approach, a name, a trade-off — the model can ask instead of guessing. `questions` is an array of 1–8 items, each `{ title (required), description?, options?, allow_custom? }`; `topic` is an optional header for the form. Limits: ≤12 options per question, ≤500-char title, ≤2000-char description, ≤300-char option text. Without `options` a question is free-text only; with options, a manual input is offered beside them only when `allow_custom` is true.

The call **blocks the turn** until the user answers: the form appears as a card **inside the assistant's reply**, on the line right after the reply's output — one tab per question, one card per question, and one submit button for the whole form. Typing clears the selected option and selecting clears the typed text. Dismissing the form, pressing Stop, or 15 minutes without an answer ends the wait too. (When the reply that asked is not on screen — e.g. the app was reloaded mid-question — the form falls back to a panel above the input box, so the waiting turn can always be unblocked.)

Every outcome returns structured JSON — never an error — so a user who was away or stopped the turn is not counted as a tool failure:

```json
{ "status": "answered", "answers": [ { "id": "q1", "question": "…", "answer": "…", "source": "option" } ] }
{ "status": "dismissed", "note": "…continue with your best judgement…" }
{ "status": "timeout", "note": "…you may ask again later…" }
{ "status": "cancelled", "note": "The turn was stopped while the question was pending." }
```

`source` is `option` when the answer was a listed choice and `custom` for typed text. Only malformed arguments (`questions` missing, empty or over 8 items) return an `Error:` result. One form is open at a time — parallel sub-agents queue theirs — and the panel stays visible when you switch to another chat, so the waiting turn cannot deadlock.

### UI

The session's working plan is mirrored under the **newest** assistant reply and updates live via `todo-state` events. The card reads the session's active list when it mounts, so a restored or reloaded conversation still shows the current plan. Collapsed it is two lines: the list title with a completed/total counter, then the running item (or the first pending one). When nothing is pending or running the card is hidden, and only the newest reply mirrors the list — historic replies stay clean. It is display-only; the model changes statuses through the `todos` tool.

### Goal loop

An unfinished list is not decoration: while the list still has `pending` / `in_progress` items, the end of a reply does **not** end the turn. The backend re-injects the fresh list (rendered from the current state, not the snapshot taken at turn start) with an instruction to keep working, and the model continues — up to **4 continuations** per turn, then the loop stops so a confused model cannot spin forever — and it says so: the transcript carries `Goal loop stopped: N item(s) are still unfinished … reply to continue` and `app.log` a `WARN` line, so a bounded pause never reads as a turn that died.

Two things end the turn without forcing the goal:

- **A pending delay timer.** The remaining items are intentionally on hold until the notification arrives.
- **An explicit `[WAIT_EVT: what you are waiting for]`** in the final answer — the same wait, for a signal the app cannot schedule (a CI run, a colleague's reply, a deployment window).

Both are logged as *Todo goal suspended*; the plan resumes by itself on the next turn, when the timer fires or the user replies. Markers (`[goal:DONE]`, `[WAIT_EVT: …]`) are control signals, not text: they are stripped from the bubble before it is stored, and a reply containing nothing else does not leave an empty bubble in the transcript.

With **no open plan** — the todos tool not in the payload, or no list open — the goal loop has nothing to continue for. A final answer that follows a tool round with a failed call is still continued **once** (failed-round nudge): the backend names the failed call and its failure line and asks the model to retry with what the failure needs, take another route, or say what is blocking — otherwise one timeout or one non-zero exit would complete the conversation over an unfinished task.

### Tips

- Have the model `list` before planning to avoid duplicate plans.
- Write actionable, verifiable items, not "handle it".
- Use `clear_completed` or `archive` at the end of a long task; leave a long-running plan open only when you want the loop to keep going.
- Todos are a model-facing plan, not a project-management system; use memory or external tools for cross-session work.
- Use `ask` when a decision needs the user's choice instead of guessing — but do not ask what the conversation already answers.

## Timers (`timer`)

### Why

Some tasks cannot finish in one turn: a 30-minute log collection, a long build, a download, a deployment, a rate-limit window. Sleeping or polling in a shell command wastes a turn and tokens. A timer lets the model end the turn and come back later — and, together with the goal loop above, it is the sanctioned way to wait.

### Tools

| Tool | Parameters | Description |
| --- | --- | --- |
| `timer_set` | one of `delay_seconds` or `at`, plus `message` and optional `label` | Schedule a one-shot timer: after a delay, or at a local wall-clock time |
| `timer_list` | — | List pending timers (id, label, fire time, remaining seconds, message) |
| `timer_cancel` | `timer_id` | Cancel |

Both forms share the window: 1 second – 30 days from now. `delay_seconds` counts from now; `at` is a local wall-clock reading — `HH:MM` or `HH:MM:SS` means the next occurrence (today at that time, or tomorrow once it has already passed today), `YYYY-MM-DD HH:MM[:SS]` pins the day (a `T` separator works too). Give exactly one of the two; both or neither comes back as an error that names the accepted spellings. The reading is resolved once into an absolute instant, so a later timezone or DST change does not reinterpret an armed timer, and a time that falls in a daylight-saving gap is rejected. The prompt's `Now:` line is present whenever the timer tool is selected — even with the voice layer off — because "tomorrow 8am" cannot be computed against a clock the model never saw. Re-arming the same message in the same session returns the pending timer instead of stacking a duplicate: cancel it first to change the time.

### Firing behavior

1. When due, the backend emits `timer-fired`.
2. The frontend injects `message` as a new user message into the session that created it:

   ```text
   ⏱️ [Timer fired: <label>]
   <message>
   ```

3. If a reply is streaming, the message is queued and sent when idle.
4. If you moved to another session, it does not hijack the current chat; a notice offers to insert the prompt into the current input box.
5. Timers survive an app restart: pending entries are mirrored to `<workspace>/.data/timers.json`, re-armed at startup, and overdue ones fire immediately. The mirror is **per workspace**, so switching the workspace flushes the current set back to the old file and arms the new workspace's set.
6. While a timer is pending — or any chat turn is still running — the app holds a shared `sleep-lock` that asks the OS not to idle-suspend (Windows `SetThreadExecutionState`, macOS IOPM assertion; on Linux it takes every inhibitor the session offers and releases each the way it was acquired). The lock is released once the last timer is gone and the turn has finished; failures are logged once and never block the timer.

### Timer bar

Above the input:

- label;
- countdown (`mm:ss` or `h:mm:ss`), with the absolute fire time (`YYYY-MM-DD HH:MM:SS`) above the message in the chip's tooltip;
- cancel button;
- a **Sleep blocked** badge while the sleep lock is held.

### Write a good message

`message` is the **only new instruction** in that future turn; it must be self-contained. Do not write "continue". State what to check, where the output is and what to do next.

Good:

```text
The log collection started at 15:07 should be finished. Check ./logs/collect-2026-09-24.log, summarize the errors by root cause, and continue with fix suggestions. If the file is missing, inspect the serve process output and explain why.
```

Bad:

```text
Continue the previous task.
```

### Limits

- Sub-agents never get the timer tools; only the main agent can schedule.
- Timers are one-shot; schedule another for a repeated wait.
- Cancelling a timer does not delete chat history.
- The app must be running to fire; timers that expire while the app is closed fire on next startup.

## Combined workflow

A typical long task:

1. `run_shell serve` starts a log collection script.
2. `todos add` records the follow-up as an open item.
3. `timer_set delay_seconds=1800` with a message describing what to check.
4. Tell the user it will continue in 30 minutes and end the turn — the goal loop stays suspended meanwhile.
5. The timer fires; the model resumes with full history and continues the plan.
6. If the user says "stop waiting", the model calls `timer_cancel` and cancels the chip.

## FAQ

| Symptom | Check |
| --- | --- |
| Memory not found | Scope; workspace switched (every scope is per workspace, `session` included) |
| `scope: "all"` cannot add | By design; add/delete need a concrete scope |
| `evolution` scope rejected | Self-evolution mode is off; the scope only exists while it is on |
| The notebook keeps filling with auto conclusions | Expected: each is distilled and `source: auto` entries are capped; delete stale ones or run `memory action="consolidate"` |
| `consolidate` reports nothing to do | Needs a cluster of ≥4 entries occupying ≥20% of the budget |
| An entry disappeared from the prompt after `apply` | It was archived under `.data/memory/evolution/archive/<skill>/`; use `phase: "restore"` to bring it back |
| Todo card not updating | Is the Todos tool enabled? Did the model call `todos`? |
| The turn keeps going after a "final" answer | The list still has open items — that is the goal loop; finish or cancel them, or wait via a timer / `[WAIT_EVT]` |
| Turn ends even though items are open | A timer is pending, the answer declared `[WAIT_EVT: …]`, or the 4-continuation budget ran out — the transcript and `app.log` say which |
| The turn seems stuck with a form open | That is `todos ask` waiting for your answers — fill the form in the assistant's reply (or above the input box) and submit, or press Stop; it also ends by itself after 15 minutes |
| Timer did not fire | Is the app running? Does `<workspace>/.data/timers.json` exist? Was the session deleted? Did the workspace switch since it was set? |
| Timer fired in another session | Normal; use **Insert into input** in the notice |
| Duplicate timers | Call `timer_list` first, then `timer_set` |
| Model keeps sleeping/polling | Enable the Timer tool and emphasize using a timer instead of `sleep` |
