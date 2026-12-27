#!/usr/bin/env python3
"""Generate `src/plugins/bridge/catalog.rs` from the real command signatures.

Levels are the human decision (below); everything else — the arg extraction, the
`json_try`/`json_ok` wrapper, the module path — is derived from
`#[tauri::command]` so the bridge cannot disagree with the IPC layer.

  python3 scripts/gen-plugin-catalog.py           report only
  python3 scripts/gen-plugin-catalog.py --emit    rewrite the generated file

Run it from anywhere: every path below derives from this file's location.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TEMPLATE = ROOT / "scripts" / "plugin-catalog-template.rs"
OUTPUT = ROOT / "src-tauri" / "src" / "plugins" / "bridge" / "catalog.rs"

# ── the decision ────────────────────────────────────────────────────────────
DENY = """
confirm_command todo_ask_reply
notify_turn_action
save_config save_soul set_model_context_length
save_sub_agent delete_sub_agent save_agent_orchestration probe_agent_cli probe_agent_cloud
save_skills_status save_skill delete_skill import_catalog_items
save_mcp_server delete_mcp_server mcp_start_stdio
save_plugin_manifest save_plugin_ipc delete_plugin export_plugin_package import_plugin_package
save_plugin_config reset_plugin_config get_plugin_page call_plugin_page_tool
app_export_backup app_import_backup backup_auto_status backup_run_now backup_list backup_restore_remote backup_test_connection set_window_vibrancy
convert_pdf_mention convert_document_mention set_workspace_dir forget_workspace
download_update open_update_file
get_plugin_events get_plugin_bus_records
enter_voice_bar resize_voice_bar exit_voice_bar start_voice_dictation stop_voice_dictation
asr_model_status asr_download_model
""".split()

TURN = "chat_completion stop_chat_completion inject_user_message request_turn_stop_summary".split()

WRITE = """
app_open_data_dir app_open_workspace_dir app_open_workspace_tmp_dir app_open_ws_data_dir
app_open_issue_page app_open_agents_dir app_open_markdown
set_chat_background use_default_chat_background clear_chat_background
app_export_pdf save_markdown_file
cancel_background_task
save_figure save_figure_html app_open_figures_dir
refresh_agent_index start_evolution_maintenance stop_evolution_maintenance
save_history delete_history delete_message delete_messages_after fork_session update_session_meta
clear_logs compact_database
mcp_stop_stdio clear_mcp_logs test_mcp_server
show_notify_card hide_notify_card focus_main_from_notify refresh_notify_backdrop
dismiss_notify_card
open_web_target open_workspace_target
start_plugin stop_plugin reload_plugins clear_plugin_logs
run_injection_probe
stop_serve_process cancel_timer snooze_timer
reveal_update_file open_release_page
save_pasted_file import_workspace_paths create_workspace_folder workspace_git_switch
""".split()

# Reads that need a hand-written arm (another plugin's id, or credentials).
# and the two large reads (paginated so one call cannot return a whole
# conversation) and the MCP registry (its env values and tokens are credentials).
SPECIAL = {"get_config", "get_plugin_config", "get_plugin_logs", "list_mcp_servers", "load_session_messages"}
# Pinned to the caller so one plugin cannot read another's settings or logs.
PIN_PLUGIN = {"get_plugin_config", "get_plugin_logs"}

# Written by hand: pinned ids and the redacted settings view.
SPECIAL_ARMS = {
    # The bridge arm reads `crate::get_config` (AppConfig) and blanks the
    # credentials: `ipc::config::get_config` puts the plaintext api_key back
    # for the UI, which a plugin must not receive.
    "get_config": "json_ok(redact_config(crate::get_config(caller.state()?)))",
    "get_plugin_config": (
        "json_try(crate::ipc::plugins_config::get_plugin_config(caller.state()?, caller.plugin.clone()))"
    ),
    "list_mcp_servers": "json_ok(redact_mcp_servers(crate::ipc::mcp::list_mcp_servers(caller.state()?)))",
    "load_session_messages": (
        "json_ok(paginate_history(crate::ipc::history::load_session_messages("
        'args.req("session_id")?, caller.app()?.clone()).await, args))'
    ),
    "get_plugin_logs": (
        "json_ok(crate::ipc::plugins::get_plugin_logs("
        'caller.state()?, caller.plugin.clone(), args.opt("limit")?))'
    ),
    "get_sleep_lock_state": (
        "json_ok(crate::ipc::tools::get_sleep_lock_state("
        "caller.app()?.state::<crate::tools::timer::SleepLock>()))"
    ),
    "list_timers": (
        "json_ok(crate::ipc::tools::list_timers("
        "caller.app()?.state::<crate::tools::timer::TimerRegistry>()))"
    ),
    # The webview hands over its own `notify` window; the bridge has no window
    # to hand over, so it hides the card by label instead.
    "focus_main_from_notify": "json_ok(focus_main_from_notify(caller.app()?))",
    "hide_notify_card": "json_ok(hide_notify_card(caller.app()?))",
    # `gate` stays `None`: the inline answers belong to the app's own pending
    # gates, which a plugin cannot reach.
    "show_notify_card": (
        'json_try(crate::ipc::notify::show_notify_card(caller.app()?.clone(), '
        'args.req("title")?, args.req("body")?, args.req("kind")?, '
        'args.opt("session_id")?, None, None).await)'
    ),
}

# Comment lines the generated file carries above one arm. Python `#` comments
# in SPECIAL_ARMS are for the maintainer and never reach the output, so an arm
# that needs prose in `catalog.rs` is listed here.
ARM_NOTES = {
    "show_notify_card": [
        "`session_id` is optional over the bridge: a card that names a",
        "conversation is opened by its click, a nameless one only restores",
        "the window. A plugin's card carries no gate actions: the inline",
        "answers belong to the app's own pending gates, and a plugin cannot",
        "reach those.",
    ],
}

LEVEL_ORDER = {"read": 0, "write": 1, "turn": 2}


def parse():
    rows = []
    for path in sorted((ROOT / "src-tauri" / "src" / "ipc").glob("*.rs")):
        text = path.read_text(encoding="utf-8")
        for match in re.finditer(r"#\[tauri::command\]", text):
            rest = text[match.end():]
            sig = re.search(r"(pub\(crate\)\s+)?(async\s+)?fn\s+([a-z0-9_]+)\s*\(", rest)
            if not sig:
                continue
            start = match.end() + sig.end()
            depth, i = 1, start
            while i < len(text) and depth:
                if text[i] == "(":
                    depth += 1
                elif text[i] == ")":
                    depth -= 1
                i += 1
            raw = " ".join(strip_comments(text[start:i - 1]).split())
            ret = " ".join(text[i:text.find("{", i)].split())
            doc = []
            for line in reversed(text[:match.start()].split("\n")):
                stripped = line.strip()
                if stripped.startswith("///"):
                    doc.insert(0, stripped[3:].strip())
                elif not stripped:
                    continue
                else:
                    break
            params = []
            for chunk in split_top(raw):
                if ":" not in chunk:
                    continue
                name, _, typ = chunk.partition(":")
                name = name.strip()
                if name.startswith("mut "):
                    name = name[4:].strip()
                if not re.fullmatch(r"[a-z_][a-z0-9_]*", name):
                    raise SystemExit(
                        f'{sig.group(3)}: cannot read the name of the parameter `{name!r}` — '
                        "a comment the parser did not strip?"
                    )
                params.append((name, " ".join(typ.split())))
            rows.append(
                {
                    "module": path.stem,
                    "name": sig.group(3),
                    "async": bool(sig.group(2)),
                    "params": params,
                    "ret": ret,
                    "doc": " ".join(doc),
                }
            )
    return rows


def strip_comments(text):
    """Drop comments from a parameter list before it is split into parameters.

    A parameter may carry a `//` note of its own — `save_history`'s `turn_id`
    does. Collapsed to one line the note lands inside the *next* parameter's
    name, and the generated arm then asks for an argument key nobody sends
    (`args.opt("// The turn this row belongs to ...")`): the build stays green
    because an argument key is only a string. Strip them here, and let the
    identifier check in `parse()` fail loudly if one ever gets through again.
    """
    text = re.sub(r"/\*.*?\*/", " ", text, flags=re.S)
    return "\n".join(line.split("//", 1)[0] for line in text.split("\n"))


def split_top(text):
    out, depth, current = [], 0, ""
    for ch in text:
        if ch in "(<[":
            depth += 1
        elif ch in ")>]":
            depth -= 1
        if ch == "," and depth == 0:
            out.append(current)
            current = ""
        else:
            current += ch
    if current.strip():
        out.append(current)
    return [part.strip() for part in out if part.strip()]


def level_of(name):
    if name in DENY:
        return "deny"
    if name in TURN:
        return "turn"
    if name in WRITE:
        return "write"
    return "read"


def arg_expr(row, param, index):
    name, typ = param
    packed = typ.replace(" ", "")
    if packed.startswith("State<") or packed.startswith("tauri::State<"):
        return "caller.state()?", None
    if packed in ("AppHandle", "tauri::AppHandle"):
        return "caller.app()?.clone()", None
    if packed.startswith("Channel<"):
        return None, f"Channel param `{name}` — cannot be bridged"
    if packed.startswith("WebviewWindow") or packed.startswith("tauri::WebviewWindow"):
        return None, f"window param `{name}` — cannot be bridged"
    if name == "plugin_id" and row["name"] in PIN_PLUGIN:
        if packed.startswith("Option<"):
            return "Some(caller.plugin.clone())", None
        return "caller.plugin.clone()", None
    if packed.startswith("Option<"):
        return f'args.opt("{name}")?', None
    return f'args.req("{name}")?', None


def summary_of(row):
    doc = row["doc"].replace('"', "'").strip()
    if not doc:
        return ""
    first = re.split(r"(?<=[.!?])\s", doc)[0]
    return first[:120]


def main():
    rows = parse()
    names = [row["name"] for row in rows]
    assert len(names) == len(set(names)), "duplicate command name"
    unknown = [n for n in names if level_of(n) == "read" and n not in names]
    del unknown

    counts = {"read": 0, "write": 0, "turn": 0, "deny": 0}
    for name in names:
        counts[level_of(name)] += 1

    print(f"# {len(names)} commands: {counts}")
    declared = set(DENY) | set(WRITE) | set(TURN)
    ghosts = sorted(declared - set(names))
    if ghosts:
        print(f"# !! declared but not a command: {ghosts}")
    print("# read set:")
    for row in rows:
        if level_of(row["name"]) != "read":
            continue
        shape = ", ".join(f"{n}:{'?' if t.replace(' ', '').startswith('Option<') else '!'}" for n, t in row["params"]
                          if not t.replace(" ", "").startswith(("State<", "tauri::State<")))
        mark = " *SPECIAL" if row["name"] in SPECIAL else ""
        print(f"  {row['name']:32s} {shape}{mark}")
    print("# write/turn pinned or denied with unusual params:")
    for row in rows:
        if level_of(row["name"]) in ("deny", "turn") and row["params"]:
            shape = ", ".join(f"{n}:{t}" for n, t in row["params"] if not t.replace(" ", "").startswith("State<"))
            print(f"  {level_of(row['name']):6s} {row['name']:32s} {shape}")

    if "--emit" not in sys.argv:
        return
    emit(rows)


def emit(rows):
    out = []
    methods = []
    arms = []
    current_module = None
    for row in sorted(rows, key=lambda r: (r["module"], r["name"])):
        name = row["name"]
        level = level_of(name)
        if level == "deny":
            continue  # hard-denied names live in HARD_DENY only
        # P4 closes the surface: every level the table declares now has an arm.
        # (`bridged: false` stays meaningful — it is how a later phase declares a
        # method one step before its arm lands, and `gate` refuses it meanwhile.)
        bridged = True
        summary = summary_of(row) if bridged else ""
        methods.append(
            f'    MethodInfo {{ name: "{name}", level: Level::{level.capitalize()}, bridged: {str(bridged).lower()}, '
            f'summary: "{summary}" }},'
        )
        if not bridged:
            continue
        if name in SPECIAL_ARMS:
            if row["module"] != current_module:
                arms.append(f"        // ── {row['module']} ──")
                current_module = row["module"]
            arms.extend(f"        // {line}" for line in ARM_NOTES.get(name, ()))
            arms.append(f'        "{name}" => {SPECIAL_ARMS[name]},')
            continue
        exprs, error = [], None
        for index, param in enumerate(row["params"]):
            expr, problem = arg_expr(row, param, index)
            if problem:
                error = problem
                break
            exprs.append(expr)
        if error:
            raise SystemExit(f"{name}: {error}")
        call = f'crate::ipc::{row["module"]}::{name}({", ".join(exprs)})'
        if row["async"]:
            call += ".await"
        wrapped = f"json_try({call})" if "Result<" in row["ret"] else f"json_ok({call})"
        if row["module"] != current_module:
            arms.append(f"        // ── {row['module']} ──")
            current_module = row["module"]
        arms.extend(f"        // {line}" for line in ARM_NOTES.get(name, ()))
        arms.append(f'        "{name}" => {wrapped},')

    body = "\n".join(methods)
    match_arms = "\n".join(arms)
    deny_body = "\n".join(f'    "{name}",' for name in sorted(DENY))
    template = TEMPLATE.read_text(encoding="utf-8")
    text = (
        template.replace("//__DENY__", deny_body)
        .replace("//__METHODS__", body)
        .replace("//__ARMS__", match_arms)
    )
    OUTPUT.write_text(text, encoding="utf-8")
    print(f"# wrote {OUTPUT.relative_to(ROOT)} ({len(methods)} methods, {len(arms)} arms)")


main()
