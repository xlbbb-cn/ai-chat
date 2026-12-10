Rabbit Chat Studio configuration has two layers:

- **Application-level**: `config.json`, `mcp_servers.json`, `sub_agents.json` in the OS app data directory.
- **Workspace-level**: `<workspace>/.data/` with the chat database, skills, memory, todos, timers, skill status, the `.data/scripts` library and the workspace MCP roster.

## App data directory

| Platform | Path |
| --- | --- |
| Windows | `%APPDATA%\com.leonard.aichat\` (Roaming) |
| macOS | `~/Library/Application Support/com.leonard.aichat/` |
| Linux | `~/.local/share/com.leonard.aichat/` |

> Store (MSIX) installs are redirected by Windows to
> `%LOCALAPPDATA%\Packages\XLBBB.RabbitChatStudio\LocalCache\Roaming\com.leonard.aichat\`.

| File | Contents |
| --- | --- |
| `config.json` | Model, API, tools, workspace, appearance, log retention, update toggles |
| `mcp_servers.json` | MCP server definitions |
| `sub_agents.json` | Sub-agents + orchestration |
| `agents/` | `llm` agent definitions (Markdown) + the `index.yaml` discovery manifest |
| `model_metadata.json` | Merged model catalogue (~2 900 entries, ~1.2 MB); refreshed at most weekly |
| `shadow/` | Primary-instance lock + one forked `config-<timestamp>-<id>/` per extra window (see [Multiple windows](#multiple-windows)) |
| `app-<date>.log` | Debug-build logs, one file per day (release builds do not write them by default) |
| `workspace/` | Default workspace |

## `config.json` fields

### Model and API

| Field | Type | Default | Description |
| --- | --- | --- | --- |
| `api_base_url` | string | `https://api.openai.com/v1` | OpenAI-compatible root URL |
| `api_key` | string | empty | Bearer key; stored in plaintext |
| `model` | string | `gpt-4o-mini` | Default model |
| `model_catalog` | string[] | `["gpt-4o-mini"]` | Model picker entries |
| `model_context_lengths` | object | `{}` | Per-model context window, e.g. `{"gpt-4o-mini": 128000}` |
| `model_metadata` | object | `{}` | Capabilities matched from the merged catalogue; local only |
| `model_reasoning_effort` | object | `{}` | Per-model thinking depth: `minimal` / `low` / `medium` / `high` |
| `model_settings` | object | `{}` | Temperature, Top P, completion limit, etc. |
| `ds_format` | boolean | `false` | Fill `reasoning_content` for DeepSeek thinking models (auto-enabled when the model id matches DeepSeek) |
| `system_message` | string | empty | Your base system prompt |
| `conversation_id_header` | string? | empty | Extra header that carries the session id, e.g. `X-Conversation-Id` |
| `custom_headers` | `{name, value}[]` | `[]` | Extra request headers added to every chat request |

### The model catalogue

Fetching models does not talk to one feed. The app downloads **three** and merges them into one entry per *normalised* name:

| Order | Source | Why |
| --- | --- | --- |
| 1 | `models.dev` | Widest coverage and the only feed with exact token limits |
| 2 | OpenRouter | Extra ids and pricing/context hints |
| 3 | `llm-metadata` | The only feed that ships `tags` (`Audio` / `Files` / `Open Weights` / `Deprecated`) |

Rules worth knowing:

- a lower-priority source only fills fields the higher-priority one left empty, and contributes models the others miss;
- a source that fails or no longer parses is skipped — the others still merge; the command only errors when nothing answered **and** no local file exists;
- names are normalised to lowercase and flattened, so a pulled id is matched against the catalogue by direct comparison; the similarity scorer only covers ids the catalogue does not know (the settings row then shows `Matched <name> · N% similarity`);
- the merged result is cached in `<app data>/model_metadata.json` and refreshed at most **weekly**, so a restart, a restart without network, or a slow mirror still serves the catalogue;
- the picker shows a spinner while a fetch runs.

`model_settings` fields:

| Field | Description |
| --- | --- |
| `temperature` | 0–2 |
| `top_p` | 0–1 |
| `reasoning_effort` | Global fallback; `model_reasoning_effort[model]` wins |
| `max_complete_tokens` | Per-reply completion limit (recommended) |
| `max_tokens` | Legacy field; also a fallback for the context window |

### Tools and workspace

| Field | Type | Default | Description |
| --- | --- | --- | --- |
| `selected_tools` | string[] | `[]` | Enabled tool ids |
| `self_evolution_mode` | boolean | `false` | Let the assistant evolve its own skills; forces `file_actions` + `memory` on |
| `plugins_enabled` | boolean | `false` | The plugin system (Tools sidebar → Plugin system, at the bottom). On, it forces the `plugin` tool into the effective tool set and advertises each declared `plugin_<id>_<tool>`; off, the plugin-manager row is hidden too. See [Plugins](Plugins) |
| `background_tools` | boolean | `false` | Advertise `run_in_background` on `run_shell` / `file_actions` search / MCP tools / `call_subagent` (Settings → Run → Background execution) |
| `parallel_tools` | boolean | `true` | Run the independent tool calls of one round at the same time (Tools sidebar → Parallel tool calls); `false` = strictly one call at a time |
| `max_parallel_tools` | number | `4` | How many calls of one round may run at once, clamped to 1–8; `1` behaves like `parallel_tools: false` |
| `max_concurrent_turns` | number | `4` | How many conversations may stream a reply at once in one window (Settings → Advanced → Max concurrent sessions); `0` = unlimited, hard cap 16. A new turn in the same session supersedes the old one and takes no extra slot |
| `memory_hint` | boolean | `true` | Prefix the newest user message with a confidence-ranked hint of matching memories (≤ 200 chars, titles only); `false` = inject nothing. See [Memory, Todos and Timers](Memory-Todos-and-Timers#the-memory-hint-on-a-request) |
| `image_compression_enabled` | boolean | `true` | Compress images before they enter the upstream request (Settings → Advanced → Compress images before sending): an inline base64 image (a pasted screenshot, an `@image` mention, a `file` part that became `image_url`) is downscaled and re-encoded. The stored message keeps the original, so every round compresses from pristine input and the transcript still shows the original; `false` = send the payload untouched |
| `image_compression_quality` | number | `88` | JPEG quality of the re-encode, clamped to 40–95; 88 is indistinguishable from the source at 100% zoom, below ~75 text in screenshots smears. An image with real transparency stays PNG (lossless, downscale only) |
| `image_compression_max_dimension` | number | `1600` | Longest edge in pixels, clamped to 320–4096, downscaled with Lanczos3; 1600 is already past what a vision encoder uses. The re-encode must save at least 3% or the original is kept, so compression can never inflate a request |
| `workspace_dir` | string? | empty | Absolute workspace path; empty = default |
| `workspace_history` | string[] | `[]` | Recently used workspaces (newest first, max 10); rendered as a picker in Settings → Workspace |
| `main_agent_max_rounds` | number | `40` | Requests the main agent may spend per turn (Settings → Advanced); `0` = unlimited, clamped to ≤ 1000 |
| `main_agent_max_tool_calls` | number | `120` | Tool calls per turn; `0` = unlimited, clamped to ≤ 5000 |
| `tool_failure_limit` | number | `3` | Consecutive failures before that **MCP** tool is disabled for the rest of the session (built-in tools are exempt); `0` = off |
| `auto_accept_confirm_kinds` | string[] | `[]` | Auto-accept kinds; `"*"` = all |

`selected_tools` values:

```text
file_actions, run_shell, memory, todo_list, timer
```

Alias: `todo`. `todo_list` is exposed to the model as `todos`. Retired ids (for example `knowledge_graph`) are dropped from `selected_tools` on load and on save.

> `self_evolution_mode: true` **forces** `file_actions` and `memory` into `selected_tools`. The app rewrites the selection on every save and on startup, so the Tools panel, a backup restore or a hand-edited `config.json` cannot switch them off while the mode is on. It also unlocks the `evolution` memory scope and lets the assistant install, edit and delete skills under `<workspace>/.data/skills`.

`auto_accept_confirm_kinds` values:

```text
dangerous, system_config, user_software, user_data, external_agent, *
```

A built-in command at risk level L0–L3 asks before it runs; auto-accepting its kind (or `*`) skips that question for the rest of the session. `external_agent` is not covered by the Tools panel's shortcuts — it is set here.

### Security and injection checks

Settings → Security (since v3.13.0) verifies two things — whether the endpoint injects anything into the prompt beyond what the request asks for:

| Field | Type | Default | Meaning |
| --- | --- | --- | --- |
| `user_injection_check` | boolean | `true` | per-turn accounting of user-content injection (Settings → Security) |
| `user_injection_threshold` | number | `256` | flag injection when the measured delta minus the estimated delta between adjacent requests exceeds this many tokens; `0` disables it |

- **Endpoint probe** (command `run_injection_probe`): sends a `hello` with no system prompt, no tools and `max_tokens: 1`, and judges deviation from `usage.prompt_tokens`; when suspicious or high-risk it sends a second request asking the model to state the instructions and callable tools it received — both requests declare zero tools, so any tool name in that self-report was inserted by the server.
- **Per-turn accounting** (command `get_user_injection_report`): `api_requests` gains the `user_chars` / `body_chars` / `prompt_estimate` columns; when the measured delta minus the estimated delta between adjacent requests exceeds the threshold it reports a user-content injection risk; negative growth caused by compression is marked `skipped`. Estimation goes through tiktoken cl100k (`chars/4` under-estimates Chinese fourfold); nothing is computed while accounting is off.
- The probe does not write `api_requests`, so it never pollutes the second check's ledger.

### Appearance, logs and updates

| Field | Type | Default | Description |
| --- | --- | --- | --- |
| `theme` | string? | `auto` | `auto` / `light` / `dark` |
| `palette` | string? | `default` | Colour scheme: `default` / `cream` / `macaron` (马卡龙, pink / white pastels with a rose-pink accent); each ships a light and a dark token set. Older values of `sakura` are migrated to `default` on load |
| `glass_effect` | string? | `standard` | Frosted-glass strength: `off` / `subtle` / `standard` / `strong` (Settings → Appearance → Frosted glass); missing means `standard`, and `off` makes the titlebar, toolbar and panel headers opaque |
| `chat_background` | string? | none | Optional chat background photo, stored as an app-data-relative path such as `backgrounds/chat-background-<id>.png`. Set by Settings → Appearance → Chat background, which copies the file into `<app data>/backgrounds/` immediately |
| `notify_when_hidden` | boolean | `true` | While the window is minimized or unfocused, show the desktop notification card and play a sound cue when a turn settles (done or failed); a turn the user stopped never notifies (Settings → Run → Allow notifications). See [Interface and Chat](Interface-and-Chat#the-notification-card) |
| `single_instance` | boolean | `false` | Release builds only. On: a second launch focuses the running window. Off: every launch becomes a window (see [Multiple windows](#multiple-windows)). Applies on next launch |
| `language` | string? | auto | `en` / `zh-CN` (an older `zh-TW` is read as `zh-CN`) |
| `logger_output` | string | `file` | `file` / `println`; debug builds only |
| `log_retention_days` | number | `90` | Request/interaction log retention; `0` = forever |
| `check_updates_on_startup` | boolean | `true` | Check for updates on startup |
| `include_prerelease_updates` | boolean | `false` | Include pre-releases |

### Full example

```json
{
  "api_base_url": "https://api.openai.com/v1",
  "api_key": "sk-...",
  "model": "gpt-4o-mini",
  "model_catalog": ["gpt-4o-mini", "gpt-4.1-mini"],
  "model_context_lengths": {
    "gpt-4o-mini": 128000
  },
  "model_settings": {
    "temperature": 0.7,
    "top_p": 0.95,
    "max_complete_tokens": 4096
  },
  "system_message": "You are a helpful assistant.",
  "selected_tools": ["file_actions", "memory", "todo_list", "timer"],
  "background_tools": true,
  "parallel_tools": true,
  "max_parallel_tools": 4,
  "image_compression_enabled": true,
  "image_compression_quality": 88,
  "image_compression_max_dimension": 1600,
  "workspace_dir": "D:/projects/my-repo",
  "main_agent_max_rounds": 40,
  "main_agent_max_tool_calls": 120,
  "tool_failure_limit": 3,
  "theme": "auto",
  "language": "en",
  "log_retention_days": 90,
  "check_updates_on_startup": true,
  "include_prerelease_updates": false
}
```

> Fully quit the app before editing `config.json`; otherwise the Settings panel may overwrite the file with its in-memory values.

## Where profiles went

The old **named profiles** feature is gone (`profiles.json` is neither written nor read any more). It was a shortcut for switching one **capability set**: `selected_tools` + sub-agents + orchestration + MCP servers. Those all live in `config.json` and `mcp_servers.json` now, so when you need several sets:

- switch **workspace** — each workspace keeps its own `.data` (skills, memory, todos, script library), and the title-bar workspace name is the switcher;
- or **export a backup** of the current configuration and restore it when you want that set back (see below);
- or simply copy `config.json`, `mcp_servers.json` and `sub_agents.json` into a few files and overwrite them when switching — quit the app completely first.

## Full export and restore

Entry points:

- title-bar `⋯` → **Export backup…** / **Restore backup…**;
- macOS native File menu;
- commands `app_export_backup` / `app_import_backup`.

Exporting locks the send button and shows progress, so the database is not written during the snapshot.

### Zip contents

```text
config.json             AppConfig
mcp_servers.json        MCP servers
sub_agents.json         sub-agents + orchestration
agents/...              `llm` agent definitions (app-wide, Markdown)
backgrounds/...         chat background photo (app-wide)
experiences/...         global experience packages (app-wide: `guide.md` + optional skill/scripts/mcp/plugin parts)
workspace/memory/...    current workspace memory
workspace/todos/...     current workspace todos
workspace/skills/...    current workspace skills
workspace/scripts/...   run_shell script library
workspace/mcp/...       self-built MCP server scripts (self-evolution mode)
workspace/mcp.conf      roster of those servers
workspace/deliver/...   sub-agent deliverables, one directory per session
workspace/skills.status skill enablement
chat.db                 SQLite snapshot (VACUUM INTO)
```

The sub-agent deliverable exchange area (`<workspace>/.data/deliver/<session-id>/`) **is** exported; it is pruned when the session is deleted.

`chat.db` is a consistent `VACUUM INTO` snapshot; the app briefly blocks sending while it is created. Import writes it back into the active workspace (see below), so a restored backup really does carry the conversation history.

**Not in the zip**: `.data/plugins` (the plugin folder) and `.data/timers.json` (pending delay timers). To move plugins, copy the whole `plugins/` directory by hand; a timer is a one-off wait bound to this machine and not worth carrying.

### Import behavior

Import:

1. reads and applies `config.json` (which may switch the workspace);
2. writes `sub_agents.json`;
3. **merges `agents/**/*.md`** into the app-global `agents/` store (an identical file is left untouched);
4. merges `experiences/` (app-wide packages; a same-slug folder is replaced, the old copy kept as `.bak.n`);
5. restores `backgrounds/` (replacing the folder) so the background path in `config.json` still resolves;
6. restores `workspace/memory`, `workspace/todos`, `workspace/skills`, `workspace/scripts`, `workspace/mcp` and `workspace/mcp.conf` into the **current** workspace's `.data`;
7. restores `workspace/skills.status`;
8. **replaces `chat.db`**. The archive's snapshot is written to a staging file beside the live database and opened there first — that is where a database written by an older version is migrated up to the current schema — and only then swapped in for `<workspace>/.data/chat.db`. The database it replaces is kept next to it as `chat.before-restore-<timestamp>.db`: a restore replaces the whole history, and that copy is the only way back. The conversation on screen starts over, because it belonged to the database that just went away.

An archive whose `chat.db` cannot be opened — a truncated download, or a file this build cannot migrate — returns that error instead of swapping: the folders from step 6 are already in place, but the running database is left untouched. Archives written before the database was part of the export simply carry no `chat.db`, and the history is left as it is.

The import also writes the app-data `mcp_servers.json`.

> This is the current import behavior; later releases may change it. Verify the import result after upgrading.

### Manual full backup

The most reliable method is to quit the app and copy both locations:

```text
<app data>/                     → config.json, mcp_servers.json, sub_agents.json,
                                  agents/, backgrounds/, experiences/,
                                  model_metadata.json, shadow/
<workspace>/.data/              → chat.db, memory/, todos/, skills/, skills.status,
                                  timers.json, scripts/, mcp/, mcp.conf, plugins/
```

Quit first so SQLite has no unflushed WAL.

## Multiple windows

`single_instance` decides whether a second launch survives at all:

- **On**: the second launch hands its arguments to the running instance and the existing window is shown and focused.
- **Off**: every launch becomes a window. The first process is the **primary** — it keeps using the shared `config.json` unchanged. Every later window is a **shadow**:

  - at startup it copies the current config into `<app data>/shadow/config-<timestamp>-<id>/config.json`;
  - `workspace_dir` in that copy is rewritten to a fork under its own `workspace/` — **two windows never share a workspace**, so they never contend for one SQLite database;
  - a shadow writes only its fork; on exit the copy is deleted and only `workspace_history` is merged back into the shared config (the shadow's temporary workspace is filtered out);
  - clearing `workspace_dir` in a shadow resets it to its own fork, never the shared default workspace;
  - a forked window says so in Settings → Workspace; a copy left behind by a crashed window is swept at the next startup.

Settings → Workspace lists the recently used directories (`workspace_history`, newest first, max 10). Picking one only *stages* it — **Save Changes** applies the switch. The workspace name in the titlebar carries a thin red underline, so a window running on a fork is easy to spot.

## Moving to a new machine

1. Old machine: fully quit the app.
2. Old machine: copy the app data directory and the current workspace `.data`.
3. New machine: install the same or a newer version.
4. New machine: launch once to create the default directories.
5. New machine: quit the app.
6. New machine: overwrite the app data files; place `.data` in the new workspace.
7. Start the app and check **Settings → Workspace** points at the right directory.
8. Check model/API key, MCP servers, sub-agents and skill toggles.
9. Open History and confirm `chat.db` was read.

If the workspace path changed, select it again in Settings or edit `config.workspace_dir`.

## Security

- API keys in `config.json` are **plaintext**.
- `auth_token` and `env` in `mcp_servers.json` are plaintext too.
- Do not commit the app data directory to Git.
- Use full-disk encryption on shared machines; protect exported zips.
- Rotate keys periodically; revoke immediately if leaked.
- Do not put production secrets in workspace files; the model can read them.

## FAQ

| Symptom | Check |
| --- | --- |
| Config changes do not apply | Fully quit and restart; did the Settings panel overwrite? |
| MCP servers disappeared after import | Copy `mcp_servers.json` manually or re-export with a current build |
| History disappeared after import | Import restores `chat.db`; look for the "Restored chat.db from backup archive" log line and for `chat.before-restore-*.db` beside the database |
| Import failed with a `chat.db` error | The archive's database could not be opened or migrated; the running database is unchanged and the workspace folders were already restored |
| Skill toggles are wrong after import | Is `skills.status` in the zip? Was it restored into the right workspace? |
| The exported zip is large | `chat.db` contains request bodies and logs; compact or lower retention first |
| Plugins did not come back with a restore | The zip has no `.data/plugins`; copy the whole `plugins/` folder by hand |
| Profiles have no skills | By design; skills are workspace state |
| Model capabilities are missing | `model_metadata.json` may predate the model; the cache refreshes weekly — fetch models again to force a merge |
