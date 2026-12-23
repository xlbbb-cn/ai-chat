# Vertical industry modules — how to add one

> Part of the Rabbit Chat Studio developer docs. Read this before adding code that
> serves **one industry** (a piece of equipment, a file format of a trade, a vendor's
> toolchain) as opposed to a capability every user gets. The index for all docs is
> [`AGENTS.md`](../../AGENTS.md); the rules that apply to every change live there.
>
> Status: **guideline, no code moved yet.** `src/domains/` and `src-tauri/src/domains/`
> do not exist until the first vertical module lands. When it does, the change log in
> `docs/agents/change-log.md` gets one row at the top and `modules.md` gets the new files.

A *vertical module* is a set of files that share one industry's vocabulary: its
data shapes, the way that data is drawn, the scripts that turn the industry's
native files into those shapes, and the prompts that drive the loop. The rest of
the application — chat, tools, plugins, figures, skills — stays generic and must
not learn the vocabulary.

The running example in this document is **CNC machining**: a shop floor where a
chat assistant helps read a G-code program, show the tool path, predict machining
time, and propose an edit to a specific cutting pass. It is used because it has
the same four parts any vertical module has — a native file format, a drawing,
a computation, and a "change this one thing" interaction — without being the
example you already have a plan for.

---

## 1. What stays generic and what becomes a module

Decide this first. Most "industry" needs are met by the generic layers and need
**no** new code in the application:

| The need | Generic answer | When it stops being enough |
|---|---|---|
| Drive a vendor tool over SSH / HTTP / a CLI | A **plugin** (`.data/plugins/<id>/`), its tools show up as `plugin_<id>_<tool>` | Never — plugins are the only extension point for external systems |
| A repeatable procedure ("how to set up a job", "which feeds and speeds to start with") | A **skill** (`.data/skills/<name>/skill.md`) | Never — a skill is text, and text is the right shape for know-how |
| Convert a native file into data the model can read | A **script** in `.data/scripts/` called through `run_shell` | When the *frontend* must also read that data to draw it |
| Show a diagram in a reply | The built-in figure kinds (`svg`, `flow`, `carve`, `mermaid`, `html-fig`) | When the drawing needs a domain-specific layout, hit-testing on parts, or is too large to inline |

A vertical module is justified when **both** of these hold:

1. The frontend has to render industry data — a tool path, a floor plan, a
   timing diagram — with interactions the generic figures do not have
   (select a part, zoom to a region, highlight what changed between two runs).
2. That data comes from **files on disk** produced by a script or fetched from
   the vendor's system, and the user must be able to reopen it later without the
   model re-emitting it.

If only the first holds, add a figure kind to `src/utils/` (the way `flow` was
added) and stop. If only the second holds, use scripts and `@` file mentions and
stop.

---

## 2. Why not `app/{ui,backend}`

The obvious cut — one folder for every industry's UI, one for its backend — is
the wrong one for this repository, for two reasons.

**It splits by technology, and the repository is already split by technology.**
`src/` *is* the frontend and `src-tauri/` *is* the backend; the boundary between
them is not a convention but a set of hard-wired paths: Vite's root and
`tsconfig.json`'s `include` on one side, Tauri's `frontendDist` and
`beforeBuildCommand` on the other, plus the Cargo path dependencies under
`src-tauri/`. Moving domain code under `app/` means either re-pointing all of
those or leaving the domain code outside the build graph.

**It splits by technology, and a vertical module is the thing that should stay
together.** The repository already keeps one domain's frontend and backend next
to each other by name: `src/api/chat.ts`, `src/types/chat.ts` and
`src-tauri/src/ipc/chat.rs` are three files with one name and one topic. A
vertical module extends that pairing; putting all UIs in one tree and all
backends in another would separate the two halves of a feature at the top level.

What the repository *does* lack is a place for **a group of frontend files that
belong to one domain**. `src/utils/` is flat and shared; a vertical module with
three renderers and a diff rule should not add four more files to it. That is the
one new directory this guideline introduces.

---

## 3. Layout

```
src/
  domains/<name>/            ONE directory per vertical module; created on first use
    index.ts                 the module's only public export — a `DomainFigure[]`
    <name>Model.ts           data shapes + parsing/validation; pure, no DOM, unit-tested
    <name>Diagram.ts / <name>Canvas.ts   drawing: model → SVG or Canvas
    <name>Diff.ts            before/after comparison (when the module supports edits)
    <name>Card.ts            the figure card: toolbar, selection, "reference in chat"
  api/<name>.ts              one file per backend ipc/<name>.rs, same name       (only if the
  types/<name>.ts            module needs to read files through IPC)              module has IPC)
  utils/figures.ts           + one entry in `FigureKind` and `FIGURE_LANGS` per new fence
  utils/figureCard.ts        + one branch in `mountFigures` that lazy-imports the module

src-tauri/src/
  domains/<name>/            only when the module needs Rust (see §6); otherwise absent
    mod.rs
    run_store.rs             read/list `<workspace>/.data/<name>/<run>/`, workspace-scoped
  ipc/<name>.rs              thin forwarder, same name as src/api/<name>.ts
  lib.rs                     `mod domains;` + the commands in `generate_handler!`

<workspace>/
  .data/<name>/<run-id>/     one directory per fetch / job / run; see §7
    manifest.json            where it came from, when, and what it contains
    raw/                     the industry's native files, unmodified
    <name>.json              the script's normalised output — what the viewer reads

.data/scripts/<name>_*.py    native file → normalised JSON (run by the model via run_shell)
.data/skills/<name>-flow/    the procedure: which script, in which order, what to check
.data/plugins/<vendor>/      the bridge to the vendor's system, if it has an API
```

`<name>` is one short lower-case word for the industry or the artifact: `cnc`,
`geotech`, `fem`, `gds`. It is used as the directory name, the fence language,
the IPC command prefix (`read_cnc_run`) and the `.data/` folder, so it must be
unambiguous and must not collide with a generic word (`chat`, `tools`, `skills`).

### Dependency rules

These are the rules that keep a module removable: deleting `src/domains/<name>/`
and the one branch in `figureCard.ts` must leave a working application.

| From | May import | Must not import |
|---|---|---|
| `src/domains/<name>/` | `utils/fenceLines`, `utils/slotTokens`, `utils/figureCard` **helpers only** (`readToken`, `watchTheme`, `createCardFrame`, `addButton`, `showUnrenderable`, `figurePlaceholder`, `savePngAs`), `utils/linkTarget`, `utils/figurePng`, `api/`, `types/`, `i18n/` | `components/`, `App.tsx`, `hooks/`, any other `src/domains/*` |
| `src/utils/figureCard.ts` | the module's `index.ts` **via dynamic `import()` only** | a static import of anything under `src/domains/` |
| `src/api/<name>.ts`, `src/types/<name>.ts` | `@tauri-apps/api`, sibling types | `components/`, `domains/` |
| `src-tauri/src/domains/<name>/` | `crate::workspace_files` (path resolution), `crate::AppState` | `crate::ipc`, `crate::llm_complete`, `crate::tools` |
| `src-tauri/src/ipc/<name>.rs` | `crate::domains::<name>` | any other domain module |

The frontend rule that matters most is the dynamic import. `figureCard.ts` is on
the transcript chunk, which is itself lazy-loaded; a static import of a domain
module would pull that industry's code (and any layout library it uses) into
every conversation. The pattern is the one `flowDiagram.ts` and
`mermaidDiagrams.ts` already follow — see §5.3.

Styling follows the same rule as code: colours only through tokens. If the
module needs a set of functional colours (tool-path feed vs rapid, strata by
depth, layer by material), add them as `--c-<name>-*` tokens in the token block
of `src/App.css`, scoped to the module's card class, and document them in
`interface-design.md` under the functional-colour list. No literal in a
component.

---

## 4. Anatomy of a module — the four parts

Every vertical module has the same four parts. Build them in this order; each one
is independently verifiable.

```
 native file ──script──▶ normalised JSON ──IPC──▶ model ──▶ drawing ──▶ card
 (G-code)     .data/scripts     .data/<name>/<run>/   domains/<name>Model.ts   Diagram.ts   Card.ts
                                                                        │
                                                          selection ──────┘ ──▶ composer text
                                                                               ──▶ model edits ──▶ confirm ──▶ plugin
```

### 4.1 Data model (`<name>Model.ts`)

A set of TypeScript interfaces for the normalised JSON, plus a `parse<X>(input: unknown)`
that validates and caps it. The parser is the module's security surface: the
file may have been produced by a vendor tool, by a script, or written by the
model, and it must not be able to make the viewer allocate without bound.

Rules:

- **Cap every collection** the way `flowDiagram.ts` caps `MAX_NODES = 48`.
  Pick the cap from the real artifact sizes of the trade, not from a guess; a
  tool path with 200 000 segments is normal, a flowchart with 200 nodes is not.
  When the cap is hit, the viewer shows the first *n* and a notice, not a blank
  card.
- **Reject unknown enum values, coerce numbers, trim strings.** Never `as X` a
  `JSON.parse` result without a validator in between.
- **Coordinates stay in the artifact's units.** Conversion to pixels is the
  drawing's job; the model keeps `mm`, `seconds`, `layer numbers`.
- **Keep it free of DOM and React** so it can be unit-tested with a sample file
  (`src/<name>Model.test.ts` beside it, run with the existing test setup).

For CNC this is `GProgram` (header, tools, work offset) and `ToolPath`
(`moves: Move[]`, each with `kind: "rapid" | "feed" | "arc"`, `from`, `to`,
`feed`, `tool`), plus a `ToolPathSummary` (total length, time estimate per
operation, bounding box).

### 4.2 Script (`.data/scripts/<name>_*.py`)

The model runs this through `run_shell`; it is not shipped in the application
binary. It converts the native file into the normalised JSON **and writes the
run directory** (§7), so the frontend never parses the native format.

- One script per direction of conversion; a second script for fetch when the
  data comes from a remote host (`<name>_fetch.py` wrapping `scp`), a third for
  diff when the module supports edits.
- Output path is always `<workspace>/.data/<name>/<run-id>/<name>.json`. The
  run id is an argument (`--run`), defaulting to a timestamp; two runs of the
  same job are two directories, never an overwrite.
- Keep the script's own dependencies in the workspace venv (the app-data
  environment, `APP_RUN_ENV/ready.json` lists what is there); a library that is
  not installed is a reason to pick a different library, not to add an
  installer.
- Follow the plugin and tool confirmation rules: a script that **writes to the
  vendor's system** is not a script, it is a plugin tool, and belongs in a
  plugin so it passes the confirmation gate.

### 4.3 Drawing (`<name>Diagram.ts` or `<name>Canvas.ts`)

Model → SVG or Canvas, with every colour read from tokens at draw time.

| Use SVG when | Use Canvas when |
|---|---|
| Fewer than ~5 000 primitives; text labels matter; the card must save as PNG and print | Tens of thousands of primitives (a tool path, a point cloud, a layout); pan/zoom is continuous |

SVG is the default because it reuses `figurePng.ts`, `svgSanitize.ts` and the
print re-render for free. Switch to Canvas only when measurement says SVG is
too slow; a Canvas card must implement its own PNG export (`toDataURL`) and
re-draw for print.

Two obligations every drawing has:

- **Theme.** Call `watchTheme(redraw)` from `figureCard.ts` and resolve colours
  in `redraw`, never once at build time. Check light, dark, every `data-palette`
  and every `data-glass` value — the matrix is in `interface-design.md`.
- **Hit-testing.** Each drawn part carries a `data-<name>-id` attribute with the
  model's id (the move index, the borehole id, the element id). Selection is a
  delegated click listener on the card that reads the attribute; the card never
  keeps a parallel array of positions.

For CNC: `toolpathDiagram.ts` draws the XY projection with rapids as dashed
hairlines and feeds as solid accent lines, arcs as paths, and labels each
operation at its first feed move. Above 20 000 moves it delegates to
`toolpathCanvas.ts`.

### 4.4 Card (`<name>Card.ts`)

The card is what `figureCard.ts` mounts. It composes the drawing with the
module's interactions and uses only the shared helpers, so the toolbar, the
placeholder, the save button and the theme hook look like every other figure's.

A module card may add:

- a **legend / layer toggle** when the drawing has functional colours;
- a **selection inspector** — a compact panel under the drawing with the
  selected part's model fields;
- a **"Reference in chat"** action (§8);
- a **diff overlay** when the module supports edits (§8.3).

It must not add: a text input that sends to the model on its own, a button that
calls a plugin tool, or any direct write to the vendor system. The card is a
viewer; edits go through the chat (§8).

---

## 5. Wiring a module into the application

Four edits in generic files. Each is one line or one branch; nothing else in
those files changes for a module.

### 5.1 Fence registration — `src/utils/figures.ts`

Add the fence language to `FigureKind` and `FIGURE_LANGS`:

```ts
export type FigureKind = /* … */ | "cnc";

const FIGURE_LANGS: Record<string, FigureKind> = {
  /* … */
  cnc: "cnc",
};
```

Extraction is identical for every kind, so this is all the scanner needs. If the
fence body is JSON and may carry its own caption, extend the `(kind === "carve" || kind === "flow")`
condition in `parseFenceMeta` to include the new kind.

Document the fence in `.data/manuals/enhanced-figures.md` (what the model writes,
what the fields mean, the size caps) — that manual is what the model reads
before drawing.

### 5.2 Dispatch — `src/utils/figureCard.ts`

Add one branch to `mountFigures`:

```ts
else if (spec.kind === "cnc") handle = await buildDomainCard("cnc", spec, index, slotKey);
```

`buildDomainCard` is a single generic function (add it once, beside the other
builders): it `import()`s `../domains/<name>/index.ts`, looks up the
`DomainFigure` whose `kind` matches, calls its `build(spec, ctx)` and treats a
failed import like a failed render (`showUnrenderable`). `mountFigures` already
runs inside an async mount path; if the current signature is synchronous, make
the domain branch pre-warm the import on the first `cnc` fence seen and keep the
placeholder until it resolves — the same shape `buildFlowCard` uses for dagre.

The module exports this contract from `index.ts`:

```ts
// src/domains/cnc/index.ts
import type { DomainFigure } from "../domainTypes";   // created with the first module
import { buildCncCard } from "./cncCard";

export const figures: DomainFigure[] = [
  { kind: "cnc", build: buildCncCard },
];
```

`DomainFigure` is a small interface (`kind: FigureKind`, `build(spec, index,
slotKey) => Promise<FigureHandle>`); it lives in `src/domains/domainTypes.ts`
and is the only file in `src/domains/` that is not a module.

### 5.3 Keep it out of the boot bundle

Verify after building: `dist/index.html` must reference only `main` and `App`,
and `dist/assets/` must contain a separate chunk for the module (Vite names it
after the dynamic import). If the module's library appears in the transcript
chunk, a static import crept in — the usual culprit is importing a type with a
value import (`import { ToolPath }` instead of `import type { ToolPath }`).

### 5.4 Backend — only if the module reads files

Skip this section if the viewer only ever renders data the model put in the
fence. It is needed when a fence says `{"ref": ".data/cnc/<run>/cnc.json"}` and
the card must open that file, or when the user reopens a past run.

Add three files, same shape as the existing `figures` domain:

```
src/types/cnc.ts         export interface CncRun { id: string; manifest: …; path: ToolPath }
src/api/cnc.ts           export function readCncRun(runId: string): Promise<CncRun>  → invoke("read_cnc_run", …)
src-tauri/src/ipc/cnc.rs #[tauri::command] read_cnc_run(state, run_id) → crate::domains::cnc::read_run(state, run_id)
src-tauri/src/domains/cnc/mod.rs + run_store.rs
```

`run_store.rs` owns two things:

- **Path resolution.** `run_id` is matched against `^[A-Za-z0-9._-]{1,64}$`,
  joined to `<workspace>/.data/<name>/`, canonicalised, and the canonical path
  must start with the canonical workspace root — the same check
  `workspace_files.rs` applies (`canonical.starts_with(&canonical_root)`). Reuse
  its resolver rather than writing a second one.
- **Size limit.** Read at most N MB (pick from the real artifact sizes) and
  return an error string the card shows as *unrenderable*, with the path so the
  user can open the file externally.

Then register: `mod domains;` in `lib.rs` (once), `pub(crate) mod cnc;` in
`domains/mod.rs`, and `ipc::cnc::read_cnc_run` in the `generate_handler!` list
under a `// Vertical modules` comment.

Rust is **not** where the native-format parser goes. The model is the only caller
of the parser, it runs through `run_shell`, and moving it into Rust would turn an
LLM tool into an application command with no UI caller. Write Rust only when the
*frontend* needs the data (this section) or when measurement shows the Python
step is too slow to wait for.

---

## 6. When a module needs Rust at all

| Need | Rust? | Where |
|---|---|---|
| Parse the vendor's file format | No | `.data/scripts/<name>_*.py` |
| Fetch files from the vendor host | No | script wrapping `scp` / `rsync`, or a plugin tool if the host has an API |
| Let the viewer open a saved run | **Yes** | `domains/<name>/run_store.rs` + `ipc/<name>.rs` |
| A command the *user* triggers from the UI (a "re-run this job" button) | Yes | `domains/<name>/job.rs` + `ipc/<name>.rs`, and it must go through the same confirmation gate a tool call does |
| Hold a connection to a piece of equipment | No — plugin | plugins are processes the manager can restart; Rust modules are not |

---

## 7. Run directories and `manifest.json`

Every fetch, conversion or job writes one directory under
`<workspace>/.data/<name>/`. The directory is the unit the viewer opens, the diff
compares and the backup snapshots.

```
.data/cnc/2026-12-14T093012-op17/
  manifest.json
  raw/op17.nc                 the G-code as it came off the CAM post
  cnc.json                    parse_gcode.py output — what the card reads
```

`manifest.json` is written by the script, not by the model, and holds what the
card and a later turn cannot infer from the data:

```json
{
  "schema": 1,
  "name": "op17",
  "created": "2026-12-14T09:30:12+08:00",
  "source": { "kind": "file", "path": "parts/op17.nc" },
  "tool": { "script": "parse_gcode.py", "version": "1.0.0" },
  "files": { "raw": ["raw/op17.nc"], "data": "cnc.json" }
}
```

`source.kind` is `file` for a workspace file or `remote` for something fetched
(`{ "kind": "remote", "host": "shop-nc1", "path": "/nc/op17.nc" }`). The host
name is what a later edit needs in order to know *where* to send a change; it
must not live only in the conversation.

Rules:

- One run per invocation; never mutate a run directory after writing except to
  add a file the manifest then lists.
- `schema` is bumped when the JSON shape changes; the parser rejects a schema it
  does not know and the card says so.
- Runs are workspace data: they ride in the backup's `workspace/` snapshot and
  are listed by `app_open_ws_data_dir`. Add `<name>` to the backup's workspace
  folder list in `backup.rs` when the module lands.

---

## 8. Edits: the viewer selects, the chat changes

A vertical module almost always ends with "change *this* one thing". The
principle is the same as for every tool in this application: **the frontend never
performs the change.** It selects a target and hands the model a reference; the
model produces the change as a tool call; the user confirms; the plugin or
script executes; the run is re-read and the viewer shows the diff.

### 8.1 Reference format

"Reference in chat" inserts a reference token into the composer:

```
@cnc:<run-id>/<kind>/<item-id>      e.g. @cnc:2026-12-14T093012-op17/move/412
```

- `<run-id>` names the run directory, so the model can open `manifest.json` and
  learn the source file or host.
- `<kind>` is the model's entity (`move`, `tool`, `operation`, `layer`,
  `borehole`…).
- `<item-id>` is the id the drawing's `data-<name>-id` carries.

Do not put free text (a coordinate, a tool name) in the token; the model reads
the item from the run file. Do not invent a new mention popup for it: the token
is plain text in the composer, and `messageHighlights.ts` may highlight the
`@<name>:` prefix with the same rule it uses for `@file` — one regex, no new
state.

### 8.2 Editing script

`.data/scripts/<name>_ops.py` turns an intent into a **reviewable** change and
never executes it: given the run id, the reference and the requested change, it
prints the concrete edit (the G-code lines to replace, the `ops` list for a
vendor build tool, the SKILL expression) and writes `proposed.json` into the run
directory. The model shows the proposal, the user confirms, the plugin applies
it. This keeps the existing confirmation gate and tool audit in the path with no
new mechanism.

Order matters where the vendor tool has preconditions (parameters before
wires in one tool, tool offsets before moves in another). The script enforces
the order; the skill documents why.

### 8.3 Showing the change

After the apply, the model re-reads into a **new** run and runs
`<name>_diff.py old-run new-run`, which writes `diff.json` (added, removed,
changed item ids per kind). The card accepts an optional `diff` and outlines
changed items in `--c-accent`, removed ones in `--c-danger`, at a width that
follows the hairline rule. The diff is data, not a colour baked into the
drawing.

### 8.4 The flow skill

`.data/skills/<name>-flow/skill.md` holds the procedure the model follows —
for CNC: *read the program → parse → show the path → read the operation list →
on an edit request, resolve the reference against the run file → propose → wait
for confirmation → apply through the plugin → re-read → diff*. It also holds the
domain rules that are not visible in code (which feed a material allows, which
operation order is safe). Skills are the right place for that text and the
repository's path-isolation rule applies unchanged.

---

## 9. Checklist for landing a module

Generic files — each change is one line or one branch:

- [ ] `src/utils/figures.ts`: `FigureKind` + `FIGURE_LANGS` (+ `parseFenceMeta` condition if the body carries a caption)
- [ ] `src/utils/figureCard.ts`: one `else if` branch through the shared `buildDomainCard`; **no static import** of the module
- [ ] `src/App.css`: `--c-<name>-*` tokens in the token block only; `interface-design.md` functional-colour list updated
- [ ] `.data/manuals/enhanced-figures.md`: the new fence documented for the model
- [ ] `docs/agents/modules.md`: the module's files listed
- [ ] `docs/agents/change-log.md`: one row at the top (date · change · modules · why)
- [ ] If IPC: `src/api/<name>.ts`, `src/types/<name>.ts`, `src-tauri/src/ipc/<name>.rs`, `domains/<name>/`, `lib.rs` registrations, `backup.rs` folder list

Module files:

- [ ] `src/domains/<name>/index.ts` exports `figures: DomainFigure[]`; nothing else is public
- [ ] `<name>Model.ts` parses with caps and no DOM; a `.test.ts` with one real sample file
- [ ] Drawing resolves colours in `redraw`, registers `watchTheme`, carries `data-<name>-id` on selectable parts
- [ ] Card uses the shared helpers; no plugin calls, no direct writes
- [ ] `.data/scripts/<name>_*.py` write `.data/<name>/<run>/` with `manifest.json`
- [ ] `.data/skills/<name>-flow/skill.md` with the procedure and the domain rules

Verification:

- [ ] `npx tsc --noEmit && npx vite build`; `dist/index.html` references only `main` and `App`; the module is its own chunk
- [ ] `cargo check --manifest-path src-tauri/Cargo.toml` when Rust was touched
- [ ] Light / dark × every `data-palette` × every `data-glass` for the card
- [ ] Open a saved run with the model offline (the card reads `.data/<name>/<run>/` only)
- [ ] Deleting the module directory and the one dispatch branch still builds

---

## 10. Worked outline — CNC machining

The example from top to bottom, so the shape is concrete. This is the plan a
module would start from, not a commitment to build it.

| Part | File | Notes |
|---|---|---|
| Normalised data | `src/domains/cnc/cncModel.ts` | `GProgram`, `ToolPath`, `ToolPathSummary`; `MAX_MOVES = 200000`, `MAX_TOOLS = 64`; units `mm`, `mm/min` |
| Script | `.data/scripts/cnc_parse_gcode.py` | G-code → `cnc.json` + `manifest.json`; supports the dialects the shop's posts emit (Fanuc, Haas, LinuxCNC) |
| Fetch | `.data/scripts/cnc_fetch.py` | `scp` from the shop host when the program lives on the controller |
| Drawing | `src/domains/cnc/toolpathDiagram.ts`, `toolpathCanvas.ts` | XY projection; rapids dashed hairline, feeds `--c-cnc-feed`, arcs `--c-cnc-arc`, hole cycles as markers; Canvas above 20 000 moves |
| Card | `src/domains/cnc/cncCard.ts` | operation list on the left, path on the right, selection inspector, "Reference in chat" |
| Fence | ```` ```cnc {"ref":".data/cnc/<run>/cnc.json"} ```` | viewer opens the run; `{"run":"<id>","highlight":"move/412"}` to pre-select |
| IPC | `read_cnc_run(run_id)` | workspace-scoped, 32 MB cap |
| Ops | `.data/scripts/cnc_ops.py` | reference + change → proposed G-code lines in `proposed.json` |
| Diff | `.data/scripts/cnc_diff.py` → `diff.json` | changed moves by index range |
| Plugin | `.data/plugins/fanuc/` | DNC upload / download, tool-offset read, program run with the confirmation gate |
| Skill | `.data/skills/cnc-flow/skill.md` | the loop, the feed/speed starting table, the safe-order rules |

The typical loop: the user attaches `op17.nc` with `@` → the model runs the
parser → replies with a `cnc` fence → the user clicks the third roughing pass →
*Reference in chat* → "increase the depth of cut here to 1.5 mm" → the model
resolves `@cnc:<run>/move/412`, runs `cnc_ops.py`, shows the proposed lines →
the user confirms → the plugin uploads the edited program → the model re-reads
and replies with a `cnc` fence carrying the diff → the changed pass is outlined
in the accent colour.
