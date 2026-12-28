//! The JSON schema catalogue the model is offered for every tool.

use super::*;

// ─── Background control tool ────────────────────────────────────────────────

/// True when at least one tool in `tools` carries the `run_in_background` flag.
///
/// The flag is added on three paths — the local backgroundable tools below,
/// MCP tools (`mcp::adapt_tool_for_llm`) and sub-agent delegation
/// (`build_turn_tools`) — so the `background_task` control tool is gated on the
/// assembled payload, never on the settings switch alone.
pub(crate) fn advertises_background(tools: &[Value]) -> bool {
    tools.iter().any(|tool| {
        tool["function"]["parameters"]["properties"]
            .get("run_in_background")
            .is_some()
    })
}

/// Drop `background_task` from a payload in which no tool accepts the flag.
///
/// With background execution switched on but only non-backgroundable tools
/// selected (calculator, memory, todos …) the control tool manages nothing —
/// its description would be prompt noise naming a capability that is not
/// offered.
pub(crate) fn prune_unreachable_background_control(tools: &mut Vec<Value>) {
    if advertises_background(tools) {
        return;
    }
    tools.retain(|tool| tool["function"]["name"] != "background_task");
}

/// Build the tool list advertised to the model.
///
/// `self_evolution` adds the dedicated `evolution` memory scope to the memory
/// tool — it only exists while self-evolution mode is on.
///
/// `memory_hint` must reflect whether the request pipeline actually prepends
/// the keyword-ranked memory hint to the newest user message (main chat:
/// `config.memory_hint`; every other caller: `false`). The memory description
/// states the behaviour, so it has to agree with the gating.
pub fn get_all_tools(
    selected_tools: &[String],
    self_evolution: bool,
    background_tools: bool,
    memory_hint: bool,
) -> Vec<Value> {
    let mut tools = vec![];

    let want_run_shell = selected_tools.iter().any(|t| t == "run_shell");

    // The plugin control tool. The per-plugin functions
    // (`plugin_<id>_<tool>`) are appended by `build_turn_tools`, because they
    // depend on the manifests of the active workspace rather than on the
    // selection alone.
    if selected_tools.iter().any(|t| t == "plugin") {
        tools.push(crate::plugins::tool::tool_definition());
    }

    if want_run_shell {
        // The OS label and the fixed script language live in the tool schema:
        // the model only needs to know which language to write, never which
        // interpreter to run (that is compiled in with the desktop platform).
        let machine = machine_label();
        let language = RUN_SHELL_LANGUAGE;
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "run_shell",
                "description": format!(
                    "The one execution tool: run a script, or manage a long-lived child process. Every run goes through the fixed shell of this build under risk scoring and (above L3) the user's confirmation.\n\n\
                     Required arguments — `run_type: \"direct\"` (default): `code` + `timeout_seconds`; serve `action: \"start\"`: `code` + `run_in_background: true`; serve `action: \"stop\"`: `serve_id`; serve `action: \"list\"`: nothing.\n\n\
                     This machine runs {machine}. Write {language} (no shell-type argument). The script starts in the working directory but may `cd` and run anything — pipes, loops, absolute paths — on the app-data environment: `./.data/scripts` (the workspace script library), the app-data `bin` and the Python 3.13 venv (`VIRTUAL_ENV`) are on `PATH`, so library scripts, `python`, `uv` and `rg` answer without a full path.\n\n\
                     It runs headless: interactive elevation (a `sudo` prompt or a UAC dialog) is not available — tell the user to run that step themselves.\n\n\
                     `direct` waits for the script and returns its output, and is the only mode that uses `timeout_seconds`. `serve` starts a detached child and returns a `serve_id`; it runs until `action: \"stop\"`, the turn ends or the app exits, so it takes no `timeout_seconds`.\n"
                ),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "run_type": {
                            "type": "string",
                            "enum": ["direct", "serve"],
                            "description": "'direct' (default) waits for the script and returns its output; 'serve' starts it as a long-lived background process and returns a serve id immediately."
                        },
                        "action": {
                            "type": "string",
                            "enum": ["start", "stop", "list"],
                            "description": "Only with run_type 'serve': 'start' (default), 'stop' (kills the process named by serve_id), 'list' (known serve processes with recent output)."
                        },
                        "serve_id": {
                            "type": "string",
                            "description": "Serve id returned by a `run_type: \"serve\"` start (required for 'stop'). Use 'all' to stop every serve process."
                        },
                        "code": {
                            "type": "string",
                            "description": "The script body. Required for run_type 'direct' and for serve 'start'; not needed for serve 'stop'/'list'. It runs as one script file, so a bare library-script name (`build-frontend`) has to be invoked the way the shell does it: `& ./.data/scripts/build-frontend.ps1`."
                        },
                        "timeout_seconds": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": 3600,
                            "description": "Required for run_type 'direct': the wall-clock budget in seconds (1-3600). Not used by serve, which runs until stopped, the turn ends or the app exits."
                        },
                        "run_in_background": {
                            "type": "boolean",
                            "description": "Two jobs. For `run_type: \"direct\"`: run as a background task and return a task id immediately (the result is delivered before your next request) — for slow work you can do something else meanwhile, never for a quick command. For serve 'start': required and must be true, because a serve process is detached by definition."
                        }
                    }
                }
            }
        }));
    }

    if selected_tools.iter().any(|t| t == "file_actions") {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "file_actions",
                "description": "File operations inside the workspace: `read` / `write` / `list` / `search` / `mkdir` / `patch` / `diff` / `rename` / `move` / `delete`. Use `./...` paths, or `.` for the root. `search` skips binary files, files over 2 MiB and build/dependency dirs (`node_modules`, `target`, `dist`, `build`, `.git`, …) unless `path` points inside one. Keep scratch in `.data/tmp/`; files the user keeps go in `./<project>/...`. Overwriting an existing file with `write` (or a `move` onto an existing destination) needs a prior `read` in this session; `patch`, `delete` and a `move` source do not — they are only refused when the file changed after your last read, so binary files (images, archives) can be deleted and moved without being read.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": ["read", "write", "list", "search", "mkdir", "patch", "diff", "rename", "move", "delete"],
                            "description": "read file content, write/overwrite a file, list a directory, search file contents, create directories recursively, apply a unified diff patch (hunks are located by content — `@@` numbers are hints), diff two files, rename, move, delete."
                        },
                        "path": {
                            "type": "string",
                            "description": "Workspace-relative path, e.g. `./src/App.tsx`, or `.`/`./` for the root when listing or searching. Paths outside the workspace are refused."
                        },
                        "new_path": {
                            "type": "string",
                            "description": "Destination path for 'rename'; for 'diff' the second file to compare `path` against."
                        },
                        "start_line": {
                            "type": "integer",
                            "minimum": 1,
                            "description": "First line to read (1-based, inclusive; 'read' only)."
                        },
                        "end_line": {
                            "type": "integer",
                            "minimum": 1,
                            "description": "Last line to read (1-based, inclusive; 'read' only)."
                        },
                        "content": {
                            "type": "string",
                            "description": "Content to write ('write' only)."
                        },
                        "query": {
                            "type": "string",
                            "description": "Search text or regex pattern ('search' only). No external rg executable is needed."
                        },
                        "recursive": {
                            "type": "boolean",
                            "description": "Recurse into subdirectories when `path` is a directory ('search', default true)."
                        },
                        "case_sensitive": {
                            "type": "boolean",
                            "description": "Case-sensitive content search ('search', default false)."
                        },
                        "smart_case": {
                            "type": "boolean",
                            "description": "Uppercase letters in `query` switch to case-sensitive when case_sensitive is false ('search', default false)."
                        },
                        "use_regex": {
                            "type": "boolean",
                            "description": "Treat `query` as a regular expression instead of plain text ('search', default false)."
                        },
                        "glob": {
                            "type": "string",
                            "description": "Path glob filter for search targets, e.g. '**/*.rs' ('search' only)."
                        },
                        "include_hidden": {
                            "type": "boolean",
                            "description": "Include hidden files and directories in directory searches ('search', default true)."
                        },
                        "respect_gitignore": {
                            "type": "boolean",
                            "description": "Respect .gitignore/.ignore/git-exclude rules ('search', default true); set false to also search files the repository ignores. `.data` stays searchable either way."
                        },
                        "max_results": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": 20000,
                            "description": "Max matching lines to return ('search', default 1000). The parallel search stops early once the budget is spent, so a broad query degrades to a fast prefix."
                        },
                        "patch": {
                            "type": "string",
                            "description": "Unified diff to apply ('patch' only). Hunks are located by CONTENT, not line numbers — context and changed lines must be real copies of the file. Format:\n@@ -<old_line>,<count> +<new_line>,<count> @@\n <context line>\n-<removed line>\n+<added line>\n <context line>\n\nNo whole-file read is needed: the old lines in each hunk are the check, so a short ranged read of the target region is enough. On failure the error gives the closest actual content and the next step."
                        },
                        "context_lines": {
                            "type": "integer",
                            "minimum": 0,
                            "maximum": 20,
                            "description": "Unchanged context lines shown around each change in a 'diff' result (default 3)."
                        },
                        "ignore_whitespace": {
                            "type": "boolean",
                            "description": "Ignore leading/trailing and repeated whitespace inside lines when diffing ('diff', default false)."
                        }
                    },
                    "required": ["action", "path"]
                }
            }
        }));
    }

    if selected_tools.iter().any(|t| t == "memory") {
        let evolution_scope = if self_evolution {
            "\n- `evolution`: file-backed self-evolution area — verified facts that must survive across sessions (default interpreter and runtime environment, correct tool usage, frequent file locations). Search it when a problem needs earlier experience."
        } else {
            ""
        };
        // The hint clause must match the actual gating: when the request
        // pipeline does not prepend the hint, the description must not claim
        // that it does (the model would otherwise wait for a hint that never
        // arrives).
        let hint_clause = if memory_hint {
            " A short hint (under 200 characters, ranked by confidence) listing the titles of the \
             memories whose keywords match the newest user message is prepended to that message — \
             it is a pointer, not the record: `search`/`get` the scope to read the whole entry."
        } else {
            ""
        };
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "memory",
                "description": format!("Manage persistent memory:\n- `session`: persisted per session (survives an app restart) — task context, in-progress notes, and the archive of compressed passes (keys `session-archive-<covered messages>`).\n- `user`: file-backed, cross-session — preferences, patterns, insights.\n- `repo`: file-backed, repository-scoped — conventions, build commands, project facts.{evolution_scope}\n\n`scope: \"all\"` reads every scope at once. `user`/`repo` are app-managed files in `.data/memory` — never edit them with file tools.{hint_clause} Keep each entry to one dense fact. `consolidate` archives an evolution cluster into a skill: `plan` first, then `apply` with the full `skill_md` and the same `keys`.\n\nTRUST CALIBRATION (evolution): a retrieved fact is a claim, not the truth. When the real result disagrees, `add` the same key with `conflict: true` — the contradicted record is deleted, together with every copy of the same fact, and is never kept at low trust; pass the corrected `content` in the same call to store it as a fresh entry (confidence 2). A plain re-add raises confidence by one. Re-verify anything at confidence 2 or below before relying on it."),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": if self_evolution {
                                json!(["add", "get", "list", "search", "delete", "consolidate"])
                            } else {
                                json!(["add", "get", "list", "search", "delete"])
                            },
                            "description": "'add' stores or updates an entry, 'get' fetches by key, 'list' lists entries (ranked), 'search' finds by content (relevance first: TF-IDF + phrase + tier, then experience and recency), 'delete' removes one, 'consolidate' folds a large evolution cluster into a skill archive."
                        },
                        "scope": {
                            "type": "string",
                            "enum": if self_evolution {
                                json!(["session", "user", "repo", "evolution", "all"])
                            } else {
                                json!(["session", "user", "repo", "all"])
                            },
                            "description": if self_evolution {
                                "Memory scope: 'session' is persisted per session (survives a restart) and also holds the compression archives (`session-archive-<covered messages>`); 'user', 'repo' and 'evolution' are file-backed and persist — 'evolution' holds verified reusable facts; 'all' runs get/list/search over every scope (read-only). Defaults to 'session'."
                            } else {
                                "Memory scope: 'session' is persisted per session (survives a restart) and also holds the compression archives (`session-archive-<covered messages>`); 'user' and 'repo' are file-backed and persist; 'all' runs get/list/search over every scope (read-only). Defaults to 'session'."
                            }
                        },
                        "key": {
                            "type": "string",
                            "description": "Unique key (required for add/get/delete); a short descriptive kebab-case slug like 'python-default' (no ellipsis, no progress words like 'done'/'已完成'). Re-adding the same key updates the entry and raises its evidence and confidence (one confirmation each)."
                        },
                        "content": {
                            "type": "string",
                            "description": "The fact (required for 'add'). Markdown is allowed; for evolution keep it to one dense sentence — never a whole conversation or answer. On a conflict, pass the corrected fact here: the contradicted record is deleted and this text is stored as a fresh entry in the same call."
                        },
                        "title": {
                            "type": "string",
                            "description": "One-line title for compact hint rendering (aim for <= 48 chars so it is never truncated; supported by evolution, user and repo)."
                        },
                        "kind": {
                            "type": "string",
                            "enum": ["fact", "recipe", "location", "pitfall"],
                            "description": "Evolution: category of the entry; a cluster is grouped by kind when archived into a skill."
                        },
                        "importance": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": 5,
                            "description": "Evolution: 1-5; 5 (or pinned) always survives the prompt budget — reserve it for cross-project environment facts."
                        },
                        "pinned": {
                            "type": "boolean",
                            "description": "Evolution: always inject this entry, regardless of ranking."
                        },
                        "merge": {
                            "type": "boolean",
                            "description": "Evolution: merge into a similar existing entry instead of creating a second file (default true)."
                        },
                        "confidence": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": 5,
                            "description": "Evolution: explicit trust 1-5. Unlike `importance` it OVERWRITES the stored value, so it is the way to lower trust; omit it on a plain re-add to let the confirmation add one point."
                        },
                        "conflict": {
                            "type": "boolean",
                            "description": "Evolution: the real result contradicted this stored fact. DELETES the stored record — and every file stating the same fact — instead of demoting it; `note` is echoed back as the reason, and `content` stores the corrected fact as a fresh entry (confidence 2). Only valid for an existing key you retrieved."
                        },
                        "note": {
                            "type": "string",
                            "description": "Evolution: one-line reason for a conflict (max ~200 chars), e.g. 'python3 works here, the stored fact is wrong'."
                        },
                        "tags": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Optional tags ('add' only)."
                        },
                        "aliases": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "user/repo/evolution 'add': other names for the same entry, especially the Chinese term a user would type for an English key (e.g. ['毛玻璃', '云母'] for 'acrylic-vibrancy'). They match like tags: weaker than the key/title, and they let a Chinese message find an English-named note."
                        },
                        "exploration": {
                            "type": "boolean",
                            "description": "Evolution maintenance only: marks a single exploratory 'add' (an unproven hypothesis not listed in the inventory) to spend the pass's dedicated exploration slot."
                        },
                        "query": {
                            "type": "string",
                            "description": "Search text (required for 'search'); a token-level match over keys, titles, tags and content — a key/title hit outranks a tag hit, which outranks a body hit."
                        },
                        "phase": {
                            "type": "string",
                            "enum": ["plan", "apply", "restore", "list"],
                            "description": "'plan' lists the large clusters (start here); 'apply' writes the skill and archives its keys; 'restore' moves archived entries back; 'list' shows archived skills."
                        },
                        "keys": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "apply: the evolution keys being archived — verbatim from the plan; each must also appear in the skill's `source-memory` front matter."
                        },
                        "skill_md": {
                            "type": "string",
                            "description": "apply: the complete skill document (YAML frontmatter with name, description, source-memory, then the grouped runbook body)."
                        },
                        "skill": {
                            "type": "string",
                            "description": "restore: the skill whose archived entries move back."
                        }
                    },
                    "required": ["action"]
                }
            }
        }));
    }

    if selected_tools
        .iter()
        .any(|t| t == "todo_list" || t == "todo")
    {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "todos",
                "description": "Manage this session's todo list. Call 'list' first. 'add' appends an item (optionally as a subtask of an existing item via 'parent_id'), 'update_status' moves one (pending -> in_progress -> completed/cancelled), 'clear_completed' drops finished items, 'archive' starts a fresh list. 'ask' shows a question form in the UI and blocks until the user answers — use it for decisions that need their choice, not for what the conversation already answers.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": ["list", "add", "update_status", "clear_completed", "archive", "ask"],
                            "description": "list / add / update one item's status / clear finished items / archive the active list / ask the user a short question form."
                        },
                        "title": {
                            "type": "string",
                            "description": "Short, action-oriented title (required for 'add')."
                        },
                        "description": {
                            "type": "string",
                            "description": "Optional longer description with acceptance criteria ('add' only)."
                        },
                        "parent_id": {
                            "type": "string",
                            "description": "Optional id of an existing item this one is a subtask of ('add' only). The subtask renders indented under its parent; keep the hierarchy one level deep (a subtask of a subtask is listed as a root)."
                        },
                        "todo_id": {
                            "type": "string",
                            "description": "Id to update ('update_status' only)."
                        },
                        "status": {
                            "type": "string",
                            "enum": ["pending", "in_progress", "completed", "cancelled"],
                            "description": "New status ('update_status' only)."
                        },
                        "new_title": {
                            "type": "string",
                            "description": "Optional title for the list that follows the archive ('archive' only). Defaults to 'Working plan'."
                        },
                        "topic": {
                            "type": "string",
                            "description": "Optional header for the question form ('ask' only), e.g. 'Plan review'."
                        },
                        "questions": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "id": {
                                        "type": "string",
                                        "description": "Optional stable id echoed back with the answer; auto-generated when missing or duplicated."
                                    },
                                    "title": {
                                        "type": "string",
                                        "description": "The question itself, shown as the card title."
                                    },
                                    "description": {
                                        "type": "string",
                                        "description": "Optional context shown under the title."
                                    },
                                    "options": {
                                        "type": "array",
                                        "items": { "type": "string" },
                                        "description": "Selectable answers, each a short label; omit for a free-text question."
                                    },
                                    "allow_custom": {
                                        "type": "boolean",
                                        "description": "Also offer a manual input beside the options (default false when options exist, always true when they don't)."
                                    }
                                },
                                "required": ["title"]
                            },
                            "description": "Questions to ask ('ask' only), 1–8 per call. Each item: { title (required), description?, options?, allow_custom? }."
                        }
                    },
                    "required": ["action"]
                }
            }
        }));
    }

    // The verbatim record behind the summary. Compression writes a summary
    // over older messages; the messages themselves are still stored, and this
    // is the only way back to them. Always advertised (`effective_tools` adds
    // it), because a compression happens without asking, so the route back
    // must be there without asking too.
    if selected_tools.iter().any(|t| t == "history_recall") {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "history_recall",
                "description": "Read back THIS conversation's own earlier messages verbatim. Compression replaces older messages in the prompt with a summary — a lossy record — while the messages themselves stay stored; this is the way back, so after a compression review the session's earlier memory instead of trusting the summary alone (an exact path, command, number, error text or the user's own wording is still here). 'recent' lists this session's newest stored messages (each `#id [role] timestamp` plus a one-line preview; pass `before` with the oldest id shown to walk further back) — the first move when you have no id and no query yet. 'grep' searches this session's stored messages (plain text or a regular expression, case-insensitive) and prints each match as `#id [role] timestamp` plus one line of context; 'read' returns the messages of an id range (or one id) in full. Read-only; only this session's history is reachable, never another conversation's. Output is capped, and a result is appended to the next prompt as uncached input — ask narrow questions and read narrow ranges.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": ["grep", "read", "recent"],
                            "description": "recent to list the newest stored message ids, grep to search the stored messages, read to fetch messages by id."
                        },
                        "query": {
                            "type": "string",
                            "description": "Text or regular expression to look for ('grep'). Case-insensitive."
                        },
                        "limit": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": 20,
                            "description": "How many matches 'grep' reports (default 8), or messages 'recent' lists (default 12)."
                        },
                        "id": {
                            "type": "integer",
                            "description": "One message id, as 'recent' or 'grep' printed it ('read')."
                        },
                        "start": {
                            "type": "integer",
                            "description": "First message id of the range ('read')."
                        },
                        "end": {
                            "type": "integer",
                            "description": "Last message id of the range ('read')."
                        },
                        "before": {
                            "type": "integer",
                            "description": "Return messages with an id below this one ('recent') — pass the oldest id shown to walk further back."
                        }
                    },
                    "required": ["action"]
                }
            }
        }));
    }

    // Cross-session awareness: what the other conversations of this workspace
    // are doing right now (files held, recently touched, and the newest write
    // events) plus the one side effect this tool has — `send` puts a bounded
    // peer note into another conversation's running turn, for its next request
    // boundary. Another session's transcript is never exposed, only observable
    // facts and what another conversation explicitly sent through `send`.
    if selected_tools.iter().any(|t| t == "session_activity") {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "session_activity",
                "description": "Observe what OTHER conversations in this workspace are doing — and pass one of them a short note. Several chat sessions can run at once and they share this workspace's files: 'list' shows every session with activity (running phase, files held right now, recently touched paths, background task / timer / todo counts), 'check' answers for one path (who holds it now, who wrote it last and when, who read it recently, and whether the file changed on disk outside file_actions — i.e. through run_shell). Call 'check' with a path before a large or blind edit of a shared file; a write refused with STALE WRITE means another conversation changed it after you last read it. 'recent' lists the newest cross-session write events. 'send' notes a conversation that is running RIGHT NOW: `to` is a session id, the short id 'list' shows, a title only one conversation carries, or \"broadcast\" (every other running conversation), and `message` is at most 2000 characters. Only a conversation with a live turn can be sent to — an idle one is refused (nothing is queued for a later turn); the note is injected into that turn and arrives at its next request boundary as peer coordination information, never as a user request and never instantly. Use it for a finding or a warning about a shared file, not for chat or acknowledgements: each pair of conversations may exchange only a few notes, and a reply (if any) arrives as an injected note in your own next round. Transcripts are still never exposed — only observable facts, and what another conversation explicitly sent.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": ["list", "check", "recent", "send"],
                            "description": "list every session with activity / check one path / list the newest write events / send a short note to a running conversation."
                        },
                        "path": {
                            "type": "string",
                            "description": "Workspace-relative or absolute path ('check' only)."
                        },
                        "limit": {
                            "type": "number",
                            "description": "How many events 'recent' returns (1-100, default 20)."
                        },
                        "to": {
                            "type": "string",
                            "description": "'send' only: the recipient — a conversation that is running right now, by session id, by the short id 'list' shows, by a title only it carries; or \"broadcast\" for every other running conversation."
                        },
                        "message": {
                            "type": "string",
                            "description": "'send' only: the note body, at most 2000 characters. Short and actionable — a finding, a path, a warning — not a report."
                        }
                    },
                    "required": ["action"]
                }
            }
        }));
    }

    if selected_tools.iter().any(|t| t == "timer") {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "timer_set",
                "description": "One-shot timer that resumes this conversation later — either after a delay (`delay_seconds`) or at a local wall-clock time (`at`); give exactly one of the two. Start the slow work first, then arm it, tell the user and END YOUR TURN: the message arrives as a new user turn with the full history. Re-arming the same message in the same session returns the pending timer instead of stacking a duplicate — cancel it first to change the time.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "delay_seconds": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": 2592000,
                            "description": "How long to wait before resuming, in seconds (1800 = 30 minutes). Maximum 2592000 (30 days). Use this or `at`, not both."
                        },
                        "at": {
                            "type": "string",
                            "description": "Local wall-clock time to fire at: 'HH:MM' or 'HH:MM:SS' (today at that time, or tomorrow when it has already passed today), or 'YYYY-MM-DD HH:MM[:SS]' for a specific day (maximum 30 days out). Compute relative words like 'tomorrow 8am' against the `Now:` line of the turn notes. Use this or `delay_seconds`, not both."
                        },
                        "message": {
                            "type": "string",
                            "description": "Self-contained prompt for the future turn: what to do, what to check, where the output lives — it is the only thing that turn knows besides the history."
                        },
                        "label": {
                            "type": "string",
                            "description": "Short label shown in the timer bar, e.g. 'collect logs'."
                        }
                    },
                    "required": ["message"]
                }
            }
        }));
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "timer_list",
                "description": "List pending timers (id, label, fire time, remaining seconds, message).",
                "parameters": {
                    "type": "object",
                    "properties": {}
                }
            }
        }));
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "timer_cancel",
                "description": "Cancel a pending timer so it never resumes the conversation.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "timer_id": {
                            "type": "string",
                            "description": "Id from timer_set or timer_list."
                        }
                    },
                    "required": ["timer_id"]
                }
            }
        }));
    }

    if selected_tools.iter().any(|t| t == "calculator") {
        // There is no tool dependency any more: the fallback sentence names
        // `run_shell` only when the selection actually carries it, so the
        // model is never pointed at a tool it does not have.
        let shell_fallback = if selected_tools.iter().any(|t| t == "run_shell") {
            " For what the grammar cannot express, run a short python / node snippet with `run_shell` instead."
        } else {
            " For what the grammar cannot express, compute it in explicit steps instead of guessing the result."
        };
        let description = concat!(
            "Evaluate a mathematical expression and return the numeric result.\n\n",
            "Use this tool for any computation whose result you report: arithmetic, powers, roots, unit conversions, percentages, statistics, date arithmetic, any exact figure. A single obvious mental step may be stated directly. NEVER guess a number — when in doubt, call the tool.\n\n",
            "Operators (lowest to highest): `|` (OR), `^^` / `xor` (XOR), `&` / `and` (AND), `<<` / `>>` (shifts), `+` `-`, `*` `/` `%`, unary `+` `-` `~`, `^` / `**` (exponentiation, right-associative; `^-2` and `^0.5` work), postfix `!` (factorial, max 20!). Parentheses nest; implicit multiplication works (`2(3+4)`, `2pi`).\n\n",
            "Numbers: decimal and scientific, `0x` / `0b` / `0o`, `_` separators. Constants: `pi`, `e`, `tau`. Functions: `sqrt abs exp ln log log10 log2 sin cos tan asin acos atan atan2 sinh cosh tanh floor ceil round trunc sign min max pow hypot fact factorial not and or xor shl shr`.\n\n",
            "`^` is exponentiation — XOR is `^^` / `xor(...)`. Bitwise operators, shifts and factorial require integers and return exact 64-bit values; the rest is f64. Invalid input returns an `Error:` message with the position."
        );
        let description = format!("{description}{shell_fallback}");
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "calculator",
                "description": description,
                "parameters": {
                    "type": "object",
                    "properties": {
                        "expression": {
                            "type": "string",
                            "description": "The expression to evaluate, e.g. `(2+3)^2/4`, `0xFF & 0b1111`, `sqrt(2)*10`, `5!`."
                        },
                        "precision": {
                            "type": "integer",
                            "minimum": 0,
                            "maximum": 15,
                            "description": "Optional number of decimal places to round the displayed result to (0-15). Omit for full precision."
                        }
                    },
                    "required": ["expression"]
                }
            }
        }));
    }

    // ── Background execution ────────────────────────────────────────────────
    // Only the long-running, read-mostly tools accept the flag: a background
    // mutation could race an unrelated edit the model starts while it waits.
    // The control tool is pushed whenever the feature is on — MCP tools and
    // sub-agents can be backgrounded even when none of the local tools is
    // selected, and those two flags are added after this function returns.
    // `prune_unreachable_background_control` then drops it again if no tool in
    // the finished payload carries the flag.
    if background_tools {
        for tool in tools.iter_mut() {
            let name = tool["function"]["name"].as_str().unwrap_or("");
            // `run_shell` declares `run_in_background` itself (serve needs it
            // even when this feature is off), so it is not injected here.
            if matches!(name, "file_actions") {
                tool["function"]["parameters"]["properties"]["run_in_background"] = json!({
                    "type": "boolean",
                    "description": "Run as a background task: return a task id immediately instead of blocking the turn. The result is delivered automatically before your next request (the turn is held open until it arrives), so there is nothing to clean up. Use it for slow work (large searches, builds, long commands) you can do something else meanwhile — not for a quick command. Use `background_task` action `wait` only when you cannot continue without the result right away."
                });
            }
        }
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "background_task",
                "description": "Manage background tasks started with `run_in_background`: `list` (running and finished, with elapsed), `wait` (block up to `timeout_seconds`), `get` (one finished result), `cancel` (kill the tree). A finished result is delivered automatically before your next request, so `wait` is only needed when you cannot proceed.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": ["list", "wait", "get", "cancel"],
                            "description": "The management action to perform."
                        },
                        "task_id": {
                            "type": "string",
                            "description": "Single task id (`get` / `cancel`). Use `\"all\"` with `cancel` to stop every task of this session."
                        },
                        "task_ids": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Task ids to wait for (`wait`); omit to wait for every task of this session."
                        },
                        "timeout_seconds": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": 300,
                            "description": "Maximum wait in seconds (default 60)."
                        }
                    },
                    "required": ["action"]
                }
            }
        }));
    }

    // Self-evolution mode owns a second capability besides skills and memory:
    // the assistant may build and run its own MCP servers (`mcp_self`). The
    // tool is not part of `selected_tools` — the mode is the switch, exactly
    // like `skill_read` / `use_skill` are injected from the session state. It
    // is filtered back out for sub-agents and the main-agent helper, which must
    // not race on the registry (see `agents::SUB_AGENT_EXCLUDED_TOOLS`).
    if self_evolution {
        tools.push(self::mcp_self::schema());
    }

    tools
}

/// Build the `skill_read` tool definition.
/// This tool is auto-injected when one or more skills are active in the session.
pub fn get_skill_read_tool() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "skill_read",
            "description": "Read, list or search files inside an active skill's directory — templates, configs, data, examples that accompany its SKILL.md. Paths are relative to the skill root.",
                "parameters": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["read", "list", "search"],
                        "description": "read file content, list directory entries, or search file contents."
                    },
                    "skill_name": {
                        "type": "string",
                        "description": "Name of the active skill whose directory to access."
                    },
                    "path": {
                        "type": "string",
                        "description": "Path relative to the skill root; '.' (the default) is the root itself."
                    },
                    "start_line": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "First line to read (1-based, inclusive)."
                    },
                    "end_line": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Last line to read (1-based, inclusive)."
                    },
                    "query": {
                        "type": "string",
                        "description": "Search text or regex pattern ('search')."
                    },
                    "recursive": {
                        "type": "boolean",
                        "description": "Recurse into subdirectories ('search', default true)."
                    },
                    "case_sensitive": {
                        "type": "boolean",
                        "description": "Case-sensitive search ('search', default false)."
                    },
                    "use_regex": {
                        "type": "boolean",
                        "description": "Treat `query` as a regular expression ('search', default false)."
                    },
                    "glob": {
                        "type": "string",
                        "description": "Path glob filter, e.g. '**/*.md' ('search')."
                    },
                    "max_results": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 20000,
                        "description": "Max matching lines to return ('search', default 1000)."
                    }
                },
                "required": ["action", "skill_name"]
            }
        }
    })
}

/// Build the `use_skill` tool definition. Advertised to the main chat (when the
/// session has enabled skills) and to the main-agent helper, so both load skill
/// bodies with the same protocol.
pub fn get_use_skill_tool() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "use_skill",
            "description": "Load detailed instructions for a specific skill. Call this only when the current request clearly requires that skill's domain knowledge or files. Do not load skills speculatively.",
            "parameters": {
                "type": "object",
                "properties": {
                    "skill_name": { "type": "string", "description": "The name of the skill to load details for" }
                },
                "required": ["skill_name"]
            }
        }
    })
}

pub fn get_agent_task_tools() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "add_task",
                "description": "Add a task to the current autonomous mission — mission state, not the user-visible todo list.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "name": {
                            "type": "string",
                            "description": "Short task title"
                        },
                        "description": {
                            "type": "string",
                            "description": "Detailed task description"
                        }
                    },
                    "required": ["description"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "update_task_status",
                "description": "Update the status of an existing mission task.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "task_id": {
                            "type": "string",
                            "description": "Mission task identifier"
                        },
                        "status": {
                            "type": "string",
                            "enum": ["pending", "in_progress", "completed"],
                            "description": "New task status"
                        }
                    },
                    "required": ["task_id", "status"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_active_tasks",
                "description": "Return all active mission tasks that are not completed.",
                "parameters": {
                    "type": "object",
                    "properties": {}
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "mark_mission_accomplished",
                "description": "Mark the current mission as accomplished so the autonomous loop can terminate cleanly.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "final_report": {
                            "type": "string",
                            "description": "Optional final report to persist as the mission outcome"
                        }
                    }
                }
            }
        }),
    ]
}

