A plugin turns a **long-lived program** into tools the model can call directly. It fills the slot next to built-in tools, scripts and MCP: a skill is prompt text, a script is a one-shot command, MCP is another protocol — a plugin is a pool of resident instances in the workspace plus a message bus.

The chain is fixed: the model calls a tool → the tool publishes on the **plugin message bus** → the bus routes the request to one of the plugin's instances → the reply returns through the same request id.

## Enabling and entry points

| Where | What |
| --- | --- |
| Tools sidebar → **Plugin system** (at the bottom) | `config.plugins_enabled`, off by default. Only then does the model receive the `plugin` tool and every declared `plugin_<id>_<tool>` |
| Tools sidebar → **Plugin manager** (the panel's last row) | Opens the plugin manager as a **modal in the main window** (not a section inside the settings sheet); the row is hidden while the plugin system is off |
| Inside the manager | Plugin list with a filter box, instance table, settings form, log tail, bus audit strip; the book icon next to the title opens "Creating a plugin", **Export** sits beside Start / Stop and **Import package** in the toolbar (see *Export and import*) |

An externally started service plugin takes its **service endpoint** and **token** from **Copy endpoint info** in the toolbar (the token alone is in `.data/plugins/.link-token`); the manager no longer displays the pair, and a `managed` service gets it in its environment.

Plugins are **workspace content**: switching the workspace switches the whole set, and running instances are stopped when you leave (they are rooted in the old folder).

## Folder and manifest

```text
<workspace>/.data/plugins/<id>/plugin.json   # manifest; <id> MUST equal the folder name
<workspace>/.data/plugins/<id>/<entry>       # entry script (server.mjs / server.py / …)
<workspace>/.data/plugins/<id>/config.schema.yaml  # optional settings form
<workspace>/.data/plugins/<id>/config.yaml         # settings values (written by the manager)
```

```json
{
  "name": "Clock",
  "version": "1.0.0",
  "description": "One line for the panel.",
  "runtime": "node",
  "entry": "server.mjs",
  "instances": 2,
  "enabled": true,
  "auto_start": true,
  "call_timeout_ms": 30000,
  "transport": "spawn",
  "subscriptions": ["clock/#"],
  "tools": [
    { "name": "now", "description": "Current time.", "parameters": { "type": "object", "properties": {} } }
  ]
}
```

| Field | Meaning |
| --- | --- |
| `name` / `version` / `description` | Shown in the panel and in tool descriptions |
| `runtime` | `auto` / `python` / `node` / `shell` / `exec`; `auto` derives it from the `entry` extension |
| `entry` | Entry file relative to the plugin folder |
| `command` + `args` | Escape hatch for a compiled binary or a vendored interpreter; wins over `runtime` |
| `env` | Extra environment variables for the child |
| `instances` | Resident instance count, default 1, clamped to 8 |
| `enabled` | Whether the plugin loads at all; a disabled plugin holds no instances and exposes no tools |
| `auto_start` | Warm the instance pool when the workspace opens (without it the **first call** still starts them) |
| `call_timeout_ms` | Per-reply deadline; `0` = the 30 s default, capped at 600 s |
| `transport` | `spawn` (default) / `service` / `both`, see below |
| `managed` | `service` only: the app starts the process itself and hands it the endpoint in its environment; a plugin that never dials fails the start |
| `subscriptions` | Bus topics this plugin listens to; `+` matches one level, a terminal `#` the rest. Empty = `<id>/#` |
| `tools` | Tools declared to the model; each becomes `plugin_<id>_<tool>` (an entry may carry its own `topic`; empty = the plugin id) |
| `menus` | Toolbar menus on the main window: each item opens a URL the plugin provides or another open action the window has (see "Toolbar menus") |
| `config_page` | HTML file for a bespoke settings page — the first choice when a generic form cannot say enough |
| `page_connect` | Loopback services that page may reach (up to 4, e.g. `http://127.0.0.1:8766`) |

A broken manifest never takes the whole load down: that plugin becomes an entry under "Manifests that could not be loaded" and the others keep working.

## Export and import

The manager moves a plugin between workspaces as **one `.zip`**:

| Action | What happens |
| --- | --- |
| **Export** (beside Start / Stop) | Packs the selected plugin: `plugin.json` at the archive root, then the entry script, the schema and its assets. Hidden files, `*.bak.*`, `node_modules/` and the cache folders stay out. `config.yaml` travels only when the plugin declares a `config.schema.yaml`, and every `secret` field is removed first — re-enter a token after importing |
| **Import package** (toolbar) | Takes a `.zip` — a package from this app, or a folder zipped by hand holding one `plugin.json` — unpacks it into the workspace and selects the new plugin. Importing over an installed plugin stops its instances and moves the old folder to `.data/plugin-backups/<id>-<timestamp>/` |
| Refused, nothing written | An archive with no `plugin.json`, two plugins in one archive, a declared `entry` or `config_schema` the archive does not carry, or a workspace already holding 32 plugins |

A package is the migration path: [Configuration and Backup](Configuration-and-Backup) does not include `.data/plugins`, so export the plugins you need before moving a workspace.

## Protocol

stdio, **one JSON object per line** (no JSON-RPC framing):

```text
host -> {"type":"hello","plugin":"clock","name":"Clock","instance":0,"instances":2,
         "workspace":"…","dir":"…/.data/plugins/clock","topics":["clock/#"],"protocol":1}
node -> {"type":"ready","plugin":"clock","version":"1.0.0","tools":["now"]}
host -> {"type":"request","id":"r1","topic":"clock","tool":"now","args":{},"session_id":"…","timeout_ms":30000}
node -> {"type":"reply","id":"r1","ok":true,"result":{"time":"12:00"}}
node -> {"type":"reply","id":"r1","ok":false,"error":"why it failed"}
```

- An instance has **15 seconds** to answer `hello` with `ready`, or it is marked failed;
- the host also sends `event` (`{"type":"event","topic":"…","payload":{…}}`), `ping` and `shutdown`;
- an instance may send `event` on its own (audited, visible in the manager), `log` (`{"level":"info","message":"…"}`) and `pong`;
- **write ONLY protocol lines to stdout**: a non-JSON line is logged and ignored, so a `print` does not kill the plugin; diagnostics go to stderr and land in the plugin's own log ring (newest 200 entries).

## Instances, scheduling and lifecycle

- A plugin runs N resident instances; the one with the **least in-flight work** takes the request, round-robin breaks ties, and a request that cannot be written fails over once to a sibling before the call errors.
- Instances start **on demand** (`ensure_started`): missing ones are spawned, dead ones pruned, and the whole pool is retried on the next call.
- A child is spawned from an explicit interpreter + entry path — **never a shell string** — with the plugin folder as its working directory and `PLUGIN_ID` / `PLUGIN_INSTANCE` / `PLUGIN_DIR` / `PLUGIN_WORKSPACE` in the environment.
- Children join the process guard (Windows job object / Unix process group), so quitting the app kills the tree.
- A workspace switch runs `stop_all()`; app exit is covered by the guard.

## Service plugins

With `transport` set to `service` (or `both`) the process talks to the app over a loopback socket instead of stdio. The endpoint is bound fresh on every launch, so it is never written to disk; two ways to get a process there.

**Started by the app** (`"managed": true`): the app spawns the process — `instances` of them — with two extra environment entries, `PLUGIN_LINK_ADDRESS` (`127.0.0.1:<port>`) and `PLUGIN_LINK_TOKEN` (the workspace secret, also in `.data/plugins/.link-token`). The process dials that address and sends as its first line:

```json
{"type":"hello","plugin":"clock","token":"<PLUGIN_LINK_TOKEN>"}
```

Start it from the manager or with the first tool call. A process that has not connected within 15 s is a failed start: the child is killed and the error names both variables. Stop ends the processes together with their sockets.

**Started by you**: run the process under your own supervisor and press **Copy endpoint info** in the toolbar — it puts `{"address":"127.0.0.1:<port>","token":"…"}` on the clipboard, which is the only place the port is visible.

The app answers `{"type":"welcome","instance":"clock#link0","config":{…}}`, then speaks the same protocol as above.

- **One connection = one instance**: connect three times for three workers, and a dropped socket only removes that instance.
- The manifest's `instances` governs the processes the app starts (spawned and `managed`), not extra service connections.
- Shutting down an attached instance just drops the socket — a process the app did not start is **never** killed.

## Settings

Two ways, the page first — with both declared the manager opens the page while the form still owns defaults and validation:

| Mode | How | UI |
| --- | --- | --- |
| Custom page (first choice) | Set `config_page` to an HTML file in the plugin folder | A main-window modal embeds that page (opened from a `page` toolbar item or the manager's settings section); layout, flow and buttons are yours |
| Declarative form | Add `config.schema.yaml` (`sections[] → fields[]`) — only for a few plain fields | The manager renders the field types below, with `default`, `required`, `min` / `max` / `step` / `max_length` / `max_items`, `options`, `advanced`, `reveal_when` and `presentation` |

### A plugin's own page (`config_page`)

`config_page` names an `.html` / `.htm` file inside the plugin folder (a relative path; one that leaves the folder is refused). The page opens in an `<iframe sandbox="allow-scripts">`: an opaque origin with no parent DOM, no app storage and no Tauri IPC, and every response pins the Content-Security-Policy to the plugin folder itself — sibling stylesheets, scripts and images load, and the network stays shut except for the loopback
services the manifest lists in `page_connect` (below). `config.yaml` is never served over that scheme; secrets reach the page only masked, through the bridge below.

**Reaching your own service.** A settings page usually wants to talk to the service the plugin
already runs (status, a login, a preview). `page_connect` is that permission: up to four
`scheme://host:port` entries, loopback hosts only (`127.0.0.1`, `localhost`, `[::1]`), an
explicit port, no path or credentials — they are added to the frame's `connect-src` and nothing
else opens; `http` / `https` / `ws` / `wss` are all allowed. An entry that breaks those rules
is dropped and listed as a diagnostic, so "I allowed it and it still fails" is usually a typo
there.

Two things bite even with the entry in place: the frame's origin is opaque, so a `fetch` arrives
with `Origin: null` and a JSON body triggers a preflight — the server must answer `OPTIONS` and
send `Access-Control-Allow-Origin: *`; a `WebSocket` is not subject to CORS at all (only the CSP
and your own server's checks), so `ws://` is the shortest path. The addresses arrive in the
`values` message as `connect`, so the page never hardcodes a port.

The page talks to the host over `postMessage`, tagged `"plugin-page"` in both directions:

| Direction | Message | Meaning |
| --- | --- | --- |
| page → app | `{"tag":"plugin-page","type":"ready"}` | The page is up; the app answers with `values` |
| app → page | `{"tag":"plugin-page","type":"values","values":{…},"secrets":["token"],"connect":["http://127.0.0.1:8766"],"theme":"dark","tokens":{…}}` | Effective settings, masked secret keys, the loopback services it may reach, the theme and its CSS custom properties |
| page → app | `{"tag":"plugin-page","type":"save","values":{…}}` | Validate and persist (the same rules as the form) |
| app → page | `{"tag":"plugin-page","type":"saved","ok":true}` or `{…,"ok":false,"errors":[{"key":"…","message":"…"}]}` | The save result |
| page → app | `{"tag":"plugin-page","type":"call","id":"1","tool":"status","args":{…}}` | Run one of this plugin's own tools (a name its `tools` declares); the app answers `result` |
| app → page | `{"tag":"plugin-page","type":"result","id":"1","ok":true,"value":…}` or `{…,"ok":false,"error":"…"}` | The tool reply, matched by `id`; calls run one at a time, in the order the page sent them |
| app → page | `{"tag":"plugin-page","type":"theme","theme":"light","tokens":{…}}` | The theme or palette changed while the modal is open |
| page → app | `{"tag":"plugin-page","type":"close"}` | Close the modal |

A `secret` field arrives as the mask and is named in `secrets`; echoing the mask back keeps the stored secret, an empty string clears it. A page that navigates away closes the modal. `call` reaches only the tools that manifest declares,
never another plugin's.

**Styling**: the frame is a separate document — the app's stylesheets do not reach it (and the page's rules do not reach the app), so the page carries its own reset, font and layout. What does reach it is `color-scheme`, and the surface behind the frame is the app's, so never hardcode a hex colour and never assume a white page: apply the `tokens` map from the `values` / `theme` message (the app's own CSS custom properties, read live) to `:root` with `setProperty`, style with `var(--c-bg)`, `var(--c-text)`, `var(--c-muted)`, `var(--c-surface)`, `var(--c-border)`, `var(--c-accent)`, `var(--c-on-accent)`, `var(--fig-font)` …, and set `document.documentElement.style.colorScheme = message.theme` so native controls and scrollbars follow.

**Every section and every field carries `key`** — it is the name stored in `config.yaml` and the anchor in the form; `title` is the text a user reads. This is a shape that loads:

```yaml
title: Clock settings          # optional form header
sections:
  - key: main                  # required on the section
    title: Clock
    fields:
      - key: timezone          # required on the field — the name in config.yaml
        type: text
        title: Time zone
        default: UTC
      - key: format
        type: enum
        title: Format
        options:
          - { value: 24h, label: 24-hour }
          - { value: 12h, label: 12-hour }
      - key: token
        type: secret           # masked in the form, stripped from an exported package
        title: API token
        advanced: true
```

A schema that does not parse is shown **verbatim** in the manager instead of the form, and the plugin keeps running. The message names the exact path (`sections[<i>].fields[<j>]`):

| Message | Meaning |
| --- | --- |
| `sections[0]: missing field 'key'` | The first section object has no `key:` line |
| `sections[1].fields[2]: missing field 'key'` | That field has no `key`; `title` alone is not an identity |
| `... .type: unknown variant 'textbox'` | `type` is not one of the types above |
| `... .options: invalid type: string` | `options` is a list of `{value, label}` mappings |
| `did not find expected key` | YAML indentation: two spaces per level, `fields:` under its section, no tabs |

`label` / `help` are accepted as aliases of `title` / `description`.

### Field types

| `type` | Control | Stored as |
| --- | --- | --- |
| `text` | one-line box (`max_length` caps it) | string |
| `multiline` | textarea (`presentation: textarea` does the same to a `text` field) | string |
| `code` | monospace, unwrapped textarea — a snippet, not prose | string |
| `number` / `integer` | number box honouring `min` / `max` / `step`; `presentation: slider` adds a track (it needs both bounds) | number |
| `boolean` | the app's 36×20 switch | `true` / `false` |
| `enum` | chips when there are at most three options, the app dropdown otherwise; `presentation: dropdown` forces the popup | one `options[].value` |
| `multiselect` | the same chips, toggled; `max_items` caps the count | array of `options[].value` |
| `path` | box + picker; `presentation: directory` picks a folder instead of a file | string |
| `url` | box + "open in the browser"; must start with `http://` or `https://` | string |
| `secret` | password box, eye toggle, × to remove the stored value; never reads back | string, masked |
| `json` | monospace textarea with a **Format** button | any JSON value |
| `list` | tag editor: Enter or `,` adds, Backspace removes the last, × removes one | `["a", "b"]` |
| `keyvalue` | name/value rows with add and remove; a name may appear once | `{name: value}`, in name order |
| `color` | swatch + hex box; `#abc` is accepted and stored as `#aabbcc` | `#rrggbb` |

A `list` / `multiselect` field also accepts one typed `a, b, c` line when the file is edited by hand: the manager splits it, trims each item and drops duplicates. A `keyvalue` field accepts a mapping, `name=value` lines, or the rows the form holds.

Section hints, all optional: `columns: 2` pairs fields up (a field sets `span: 2` to stay full width), `collapsed: true` starts the section folded, and `note:` is a static line under the description.

The reference **`echo`** plugin ships one field of every type in a folded *Field showcase* section — open it in the manager to see what each control looks like.

- Values live in `config.yaml` inside the plugin folder, so a plugin stays **self-contained and copyable**;
- a `secret` field reads back as a mask after saving; submitting the same mask means "unchanged";
- a save validates field by field and hands field-level errors back to the form;
- a successful save **hot-pushes** `{"type":"config","config":{…}}` to every ready instance — no restart. Instances also see the values in `welcome.config`, or read `config.yaml` / `PLUGIN_DIR` themselves.
- **The model has no way to write settings**: the `plugin` tool deliberately has no action that edits config, so a prompt-injected turn cannot retarget a plugin.

## Calling the app (IPC)

Everything above is "model/host → plugin". The IPC bridge runs the other way: the plugin publishes an **ordinary `event` frame** on `ipc/call` and the bridge answers on `ipc/reply` with the same kind of frame — no new frame type, no second socket, so both transports (`spawn`, `service`) already carry it and `plugin` action `publish` can replay a call by hand.

It is **off by default**. The manager's IPC section takes one entry per line:

| Input | What a line is | Examples |
| --- | --- | --- |
| Allowed methods | a command wire name, or a prefix ending in `*` | `ipc.status`, `load_session_*`, `chat.*` |
| Subscribed events | an app event name, or a prefix ending in `*`; a match is pushed as `ipc/emit/<name>` to **every** instance of the plugin | `chat-*`, `turn-state` |
| Allow turns | a switch; `chat.send` / `chat.stop` must be named in the methods list *and* switched on here | — |

`allow` and `events` share one wildcard rule — **only a trailing `*`** (`chat.*` is every chat verb, `chat-*` every chat event), no `?`, no wildcard in the middle. A method name is the `#[tauri::command]` wire name (`src/api.ts` passes the same string to `invoke`); six verbs are bridge-native:

| Method | Level | What it does | Result |
| --- | --- | --- | --- |
| `ipc.status` | read | what this gate **actually** allows (always available, never listed) | `{enabled, allow, events, turns, budget, methods[], denied[]}` |
| `chat.messages` | read | one session in the shape a turn sends upstream | `{session_id, count, messages}` |
| `chat.new` | write | create a session, or title an existing id | `{session_id, title}` |
| `chat.append` | write | record one message, start nothing; an unknown id becomes an untitled session | `{session_id, row_id}` |
| `chat.send` | turn | write one user message **and** start the turn that answers it | `{session_id, turn_id, created, row_id}` |
| `chat.stop` | turn | stop the turn that is running | `{session_id, stopped}` |

The five verbs split by intent: `chat.messages` reads; `chat.new` / `chat.append` only write, and that is the path for text the plugin already has — do not smuggle a line through a whole turn; `chat.send` is the only one that makes the model speak; `chat.stop` closes.

**The three cases of `chat.send` are the contract**: no `session_id` mints one (titled from the first 40 characters of `content`), an idle session takes the message, and a session already **running** answers `session_busy: …` with not a byte written — `TurnRegistry::begin_exclusive` decides under one lock, so a plugin can never supersede the user's turn.

The answer arrives as events; `chat.send` returns before the first token exists:

- `ipc/emit/chat-token` = `{turn_id, text}`, `chat-done` = `{turn_id}`, `chat-error` = `{turn_id, error}`;
- none of the three carries a `session_id`;
- they are the **app's** stream, not the plugin's own: `"events": ["chat-*"]` also delivers the user's window turns plus `chat-reasoning-token` / `chat-usage` / `chat-retry` / `chat-notice` / `chat-injected` — keep the `turn_id` `chat.send` handed you (`ipc:<plugin id>:<uuid>`) and drop the rest;
- `ipc.events` is not the bus: **no `subscriptions` entry is involved**, a match is pushed straight to every instance.

```js
// one call: an ordinary event frame in, an ordinary event frame out
send({ type: "event", topic: "ipc/call",
       payload: { id: "c1", method: "chat.send", args: { content: "…" } } });
// <- { type: "event", topic: "ipc/reply",
//      payload: { id: "c1", ok: true, result: { session_id, turn_id, … } } }
```

Boundaries:

- Two separate caps: `calls_per_minute` (120) for everything, `turns_per_minute` (2) only for the methods that *start* a turn; `chat.stop` is deliberately outside the turn budget (stopping has to work exactly when the budget is spent), and `0` disables either.
- Every call lands in a 200-entry audit ring (event `plugin-ipc`) the manager shows.
- Some methods **never open**, whatever the manifest says: the user's own decision gates (`confirm_command`, `todo_ask_reply`), everything that rewrites configuration / workspace / backups / updates / plugin packages, and every writer of the capability catalogue the model loads on its next turn (skills, sub-agents, MCP servers, experiences, probes).
- Rows a plugin writes emit `history-changed` and the history list plus any open conversation refresh; but a plugin turn is **not livestreamed into the window** — tokens reach the plugin, and the user sees the settled result.
- It is not a sandbox: the plugin process already runs with your privileges; the bridge is the least-privilege, audited path.

## Converting documents

An `@file` mention is turned into Markdown *before* the turn is built, cached under `.data/tmp/doc/`, and inlined as text — so every model can read it and no `file` part is ever created. Four containers are built in (`.docx`, `.odt`, `.pptx`, `.xlsx`); a plugin adds the rest by declaring converters:

```json
{
  "tools": [{ "name": "rtf", "description": "RTF to text" }],
  "converters": [{ "extension": "rtf", "unit": "paragraph", "tool": "rtf" }]
}
```

- `@notes.rtf#2` calls the declared tool with `{path, extension, unit}`; the plugin opens the file itself, so the bytes never travel through the bus.
- The reply is the text. `split` (default `"\n\n"`) cuts it into the units `#N` counts, and `unit` is the word the composer shows (a word it does not know is shown as written).
- A **built-in always wins**: declaring `docx` does not replace the built-in reader, because `@report.docx` must mean the same thing on every machine.
- The list reaches the composer through `convertible_extensions` — it refreshes at startup, when the window regains focus and when the plugin manager closes, so a new parser shows up in the `@` popup without a restart.

## Toolbar menus

A plugin can put menus on the main window's toolbar: a button that opens an address it provides, or another open action the window already has. Menus live in `plugin.json` (no instance has to be running), show while the plugin system is enabled and the plugin is `enabled`, and refresh when the window regains focus.

```json
{
  "config_page": "page.html",
  "menus": [
    {
      "label": "Dashboard",
      "title": "Open the plugin dashboard",
      "icon": "globe",
      "items": [
        { "label": "Open dashboard", "action": { "type": "url", "url": "http://localhost:8080" } }
      ]
    },
    {
      "label": "Reports",
      "items": [
        { "label": "Latest report", "action": { "type": "file", "path": "reports/latest.html", "mode": "reveal" } },
        { "label": "Tools panel", "action": { "type": "panel", "panel": "tools" } },
        { "label": "Settings", "action": { "type": "page" } }
      ]
    }
  ]
}
```

- A menu with one item is a plain toolbar button (click runs it); several items open a dropdown (the button carries a `⌄` caret).
- `action.type` is a closed set: `page` (open this plugin's own `config_page` in a main-window modal — **the settings entry to give a plugin that declares one**; dropped when the manifest declares no `config_page`), `plugin` (open this plugin's settings in the plugin manager — the fallback when there is no page, and where the manifest, the IPC policy and the instances are edited), `url` (external address, `http(s)` only, re-validated by the backend), `panel` (main-window sidebar: `settings` / `skills` / `history` / `tools` / `mcp` / `agents`), `file` (workspace file, `mode` `open` (default) or `reveal`, sandboxed by the backend).
- `label` is required (an empty one drops the menu/item), `title` is the tooltip, `icon` is one of `link` / `globe` / `book` / `settings` / `file` / `history` / `tools` / `robot` / `plug` (anything else uses the plugin glyph). Limits: 8 menus per plugin, 16 items per menu, labels 40 characters.
- At most three menus sit in the row; the rest fold from the start, and the row otherwise keeps only what fits: entries fold in order into the `⋯` folded card, which lists only what was folded (folded built-in tools / folded plugin menus — not a repeat of the row, and History / Settings never appear there) while the labels stay until the bare icon row already fills 80% of the available width, so the whole set stays one click away; long labels are ellipsized with the full text in the tooltip, and History / Settings are never pushed out. Total menus across all plugins are capped at 32.
- A dropdown floats on the window layer (`Portal` + fixed positioning): right-aligned with its button, pulled back inside a narrow window, flipped up and scrolled inside the panel when the window is short — so the toolbar's own width re-planning never cuts it off.
- A malformed action is refused when clicked, never a crash.

## What the model sees

Two tool surfaces, one bus:

- the **`plugin` control tool**: `list` (start here), `call` (`{plugin, tool, args}`, optional `topic` / `timeout_ms`), `publish` (fan one event out to every instance subscribed to a topic, no reply), `events` (read instance-pushed events, optionally `drain`), `status` (per-instance state, pid, in-flight count, restarts, last error), `logs` (the plugin log ring) and `start` / `stop` / `reload` (lifecycle);
- **each declared tool** appears directly as `plugin_<id>_<tool>` (capped at 64, sorted by function name because the tool list sits in the cached request prefix). Both routes end in `PluginHost::call`.
- A manifest written **mid-turn**, or reloaded, is callable on the next request (the same rebuild condition as MCP's `mcp_revision`).
- **No confirmation prompt**: a plugin is workspace content you installed, at the same trust level as a skill's scripts, and it never receives a shell — `run_shell` remain the risk-scored path.

## Writing a minimal plugin

```json
{ "name": "Echo", "version": "1.0.0", "runtime": "node", "entry": "server.mjs",
  "tools": [{ "name": "echo", "description": "Return the text unchanged.",
              "parameters": { "type": "object", "properties": { "text": { "type": "string" } } } }] }
```

```js
// server.mjs — protocol lines on stdout only, diagnostics on stderr
import { createInterface } from "node:readline";

const send = (obj) => process.stdout.write(JSON.stringify(obj) + "\n");
createInterface({ input: process.stdin }).on("line", (line) => {
  const msg = JSON.parse(line);
  if (msg.type === "hello") return send({ type: "ready", version: "1.0.0" });
  if (msg.type === "request") {
    const text = msg.args?.text ?? "";
    return send({ type: "reply", id: msg.id, ok: true, result: { text } });
  }
  if (msg.type === "ping") send({ type: "pong" });
});
```

Workflow:

1. create the folder and files with `file_actions` (workspace-relative `./.data/plugins/<id>/…`);
2. `plugin` action `reload` re-reads the manifests, `list` confirms the plugin, `start` spawns the pool;
3. in chat, call `plugin_<id>_<tool>` directly, or `plugin` action `call`;
4. enable the plugin system first (Tools sidebar, at the bottom), otherwise no plugin tool reaches the model.

## Boundaries and rules

- **Never put credentials in the plugin folder**: read them from settings values (a `secret` field).
- A child is not a shell: put shell semantics in a script the plugin calls itself.
- A `.js` entry inside a `"type": "module"` workspace is ESM — name it `server.mjs`, or use CommonJS with `server.cjs`.
- One plugin, one purpose: its tools share one instance pool and one settings page.
- A reply is text the model reads: keep it small, structured and free of ANSI noise.
- **Backups do not include `.data/plugins`**: export the plugins you need as packages before migrating a workspace (see *Export and import*).

## FAQ

| Symptom | Cause and fix |
| --- | --- |
| The model sees no plugin tools at all | The plugin system is off in the Tools sidebar; turning it on needs no restart, it applies to the next request |
| A plugin shows "could not be loaded" | `plugin.json` failed to parse, or `<id>` does not match the folder name; check the manager's issues and the log |
| An instance stays "Starting" and then "Failed" | No `ready` within 15 s: the entry script crashed, or stdout is polluted — read the plugin log |
| Calls time out | The reply deadline is 30 s by default (`call_timeout_ms`, max 600 s); report progress or split long work |
| A service plugin cannot attach | Stale endpoint/token or nothing listening; press **Copy endpoint info** again and confirm the process dials the current workspace's `127.0.0.1:<port>`. A `managed` one receives both in its environment — check it reads `PLUGIN_LINK_ADDRESS` and `PLUGIN_LINK_TOKEN` before dialling |
| Settings changed but the plugin ignores them | The plugin does not listen for `{"type":"config"}`, or no instance was ready; `stop` then `start` once |
| Every plugin disappeared after a workspace switch | Expected: plugins are workspace-scoped, and the new workspace needs its own copy |

## Related pages

- [Tools Overview](Tools-Overview) — tool switches and risk levels
- [MCP Servers](MCP-Servers) — the other way to bring in external tools
- [Workspace and Data](Workspace-and-Data) — the `.data` layout
- [Configuration and Backup](Configuration-and-Backup) — what a backup contains and how to migrate
