//! One chat turn: tool assembly, the agent loop and the `chat_completion`
//! command. The engine runs on the [`crate::turn::LlmTurn`] base — identity,
//! config, cancellation, progress, injections, budget and the private MCP
//! pool all come from it; turn-scoped emission is `turn.emit_*`.

use super::*;

/// The external-wait branch, worded once so the turn-start policy block and
/// the goal-loop continuation message cannot describe the same rule twice.
const WAIT_EVT_TIMER: &str = "When the remaining work waits on an external event, arm a \
delay with the `timer` tool — a pending timer suspends the goal loop and its message resumes \
the plan; if the wait cannot be scheduled, write [WAIT_EVT: what you are waiting for] in your \
final answer instead. Either one ends the turn and the plan resumes on the next turn.";

const WAIT_EVT_PLAIN: &str = "When the remaining work waits on an external event, write \
[WAIT_EVT: what you are waiting for] in your final answer — that ends the turn without forcing \
the goal, and the plan resumes on the next turn.";

/// The todo policy block. Policy ONLY: the actions and the status ladder live
/// in the `todos` tool description (emitted under the same `selected_tools`
/// condition, so it is always in the request whenever this block is) and the
/// `[goal:DONE]` / external-wait rule lives in the goal-loop continuation, at its
/// point of use. Restating them here cost ~330 characters a turn and drifted:
/// the block used to end the loop "when the goal is reached", while the
/// continuation demands every item be done.
const TODO_GUIDANCE: &str = "TODOS: `todos` is this session's plan — `list` it before planning, \
`add` items when a multi-step task begins, and continue the existing list instead of starting a \
second one (the tool description carries the actions). Unfinished items keep the turn going: the \
goal-loop continuation states the [goal:DONE] and wait rules in full.";

// ─── Chat command ─────────────────────────────────────────────────────────────

/// Same as [`log_event`], for helpers that hold `&AppState` instead of the
/// Tauri `State` wrapper.
fn log_app_event(state: &AppState, level: &str, message: String) {
    if let Ok(logger) = state.logger.lock() {
        logger.log(level, &message);
    }
}

/// Everything the system prompt needs, built once per turn.
struct PromptBundle {
    system_content: String,
    loaded_skills_content: String,
    active_skill_dirs: Vec<(String, PathBuf)>,
    skill_evolution_root: Option<PathBuf>,
    enabled_agents: Vec<agents::SubAgent>,
    activated_skills: Vec<String>,
    workspace_dir_for_roots: PathBuf,
}

/// Build the stable system prefix for one turn: skills, self-evolution
/// guidance, scripts, figures, agents, memory/timer/todo policy and embedded
/// roles. Pure reads plus one DB lookup; the caller owns everything returned.
fn build_prompt_bundle(
    state: &AppState,
    config: &crate::AppConfig,
    messages: &[ChatMessage],
    skill_ids: &[String],
    session_id: &str,
    subagents_enabled: bool,
) -> PromptBundle {
    let workspace_dir_for_roots = crate::util::lock_recover(&state.workspace_dir).clone();

    // 1. Skills already loaded earlier in this session. The UI records the
    // names explicitly on each message (`loaded_skills`) — explicit state
    // instead of scanning message text, which broke silently whenever the UI
    // event plumbing changed.
    let mut activated_skills = collect_loaded_skills(&messages);
    // `{skill:<name>}` in the newest user message is a direct request: load the
    // skill up front (instructions + its tools) instead of waiting for a
    // `use_skill` round.
    for name in explicit_skill_invocations(&messages) {
        if !activated_skills.iter().any(|existing| existing == &name) {
            activated_skills.push(name);
        }
    }

    // Remember the newest user message so `memory consolidate` `apply` can
    // verify the user actually asked for a tidy-up (a destructive archive).
    crate::tools::memory::note_last_user_message(session_id, &last_user_text(&messages));

    let mut system_content = config.system_message.clone(); //top-level system instructions from config
    // "Accuracy rules" (Settings → System, off by default): a fixed block that
    // follows the interface language. Sits right after the user's own system
    // message and before every other app block; renders from config only, so
    // the byte-identical prefix the provider cache needs survives.
    let accuracy = crate::prompt::accuracy_guidelines_block(
        config.accuracy_guidelines,
        config.language.as_deref(),
    );
    if !accuracy.is_empty() {
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&accuracy);
    }
    let mut loaded_skills_content = String::new();
    let mut available_skills_info = String::new();
    // Track active skill name→directory pairs for skill_read tool injection.
    let mut active_skill_dirs: Vec<(String, PathBuf)> = Vec::new();

    // The machine's OS name and version are advertised by the `run_shell` tool
    // schema itself (tools::get_all_tools), next to the fixed script language
    // they explain, instead of sitting in this system prompt.
    // Per-turn text does not belong in this string. Explicit invocation, the
    // agent pick and the "no sub-agents needed" hint all depend on the newest
    // message or on the selector; splicing them in here made the whole system
    // message — plus everything after it (skill context, summary, history) —
    // miss the provider's prefix cache on exactly those turns.
    // `build_initial_messages` renders them into `CONTEXT_TURN_MARKER` at the
    // tail of the request instead, after the append-only history.

    // Batching guidance. Only advertised while the switch can actually
    // parallelise: with `parallel_tools` off (or a concurrency of 1) the round
    // runs one call at a time, and the hint would be a lie.
    if config.parallel_tools && config.max_parallel_tools > 1 {
        system_content.push_str(
            "\n\nTool calls: independent calls can be emitted in ONE response and then run at the \
            same time — file reads, searches, `run_shell`, MCP tools and sub-agent \
            delegations. A call that writes files, touches memory/todos/timers or loads a skill \
            runs alone and splits the round, so only batch calls that do not depend on each \
            other's result.",
        );
    }

    let ws_skills_dir = crate::workspace::skills_root(&workspace_dir_for_roots);

    // Self-evolution mode: the assistant owns `<workspace>/.data/skills` and may
    // install/edit/delete skills through `file_actions`. The one root is handed
    // to the tool layer below — without it every skill write is rejected.
    let skill_evolution_root = skills::self_evolution_skill_root(
        Some(&workspace_dir_for_roots),
        config.self_evolution_mode,
    );

    for skill_name in skill_ids {
        if let Ok(resolved_skill) = skills::resolve_skill_by_name(&ws_skills_dir, skill_name) {
            let skill = resolved_skill.skill;
            // Track skill dir for skill_read tool injection
            if !active_skill_dirs.iter().any(|(n, _)| n == &skill.name) {
                active_skill_dirs.push((skill.name.clone(), resolved_skill.skill_dir.clone()));
            }

            // Keep the available-skills listing stable across turns (prompt-cache
            // friendly): activated skills stay listed here AND additionally get
            // their full instructions appended to the loaded-skills block below.
            available_skills_info.push_str(&format!("- {}: {}\n", skill.name, skill.description));
            if activated_skills.contains(&skill.name) {
                push_loaded_skill_block(
                    &mut loaded_skills_content,
                    &skill,
                    &resolved_skill.skill_dir,
                    &resolved_skill.skill_file,
                );
            }
        }
    }

    // Skills loaded earlier in this session but no longer among the selected
    // `skill_ids` (e.g. loaded dynamically, or deselected afterwards) keep
    // their instructions pinned, so `use_skill` can report them as loaded
    // without their content silently disappearing from the context.
    for skill_name in &activated_skills {
        if skill_ids.iter().any(|id| id == skill_name) {
            continue;
        }
        if let Ok(resolved_skill) = skills::resolve_skill_by_name(&ws_skills_dir, skill_name) {
            let skill = resolved_skill.skill;
            if !active_skill_dirs.iter().any(|(n, _)| n == &skill.name) {
                active_skill_dirs.push((skill.name.clone(), resolved_skill.skill_dir.clone()));
            }
            push_loaded_skill_block(
                &mut loaded_skills_content,
                &skill,
                &resolved_skill.skill_dir,
                &resolved_skill.skill_file,
            );
        }
    }

    if !available_skills_info.is_empty() {
        let skills_sys_msg = format!(
            "Available skills — descriptions only; `use_skill` loads the full instructions when \
            the request clearly needs them:\n{}",
            available_skills_info
        );
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&skills_sys_msg);
    }

    // ── Plan mode (built-in skill `plan-mode`) ──────────────────────────────
    // Appended only while the mode is on and never recorded in
    // `loaded_skills`: turning the mode off must take the instructions away
    // with the next turn. The bytes are stable for one conversation (the plan
    // path plus fixed text), so the prefix cache is unaffected while the mode
    // stays on.
    if config.plan_mode {
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&crate::plan::prompt_block(&session_id));
    }

    // ── Research mode (built-in skill `research-mode`) ──────────────────────
    // Same contract as plan mode: appended only while the mode is on and never
    // recorded in `loaded_skills`. `plan_mode` wins when both flags are set —
    // its tool payload has no `research` tool.
    if config.research_mode && !config.plan_mode {
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&crate::research::prompt_block(&session_id));
    }

    // ── Self-evolution guidance ─────────────────────────────────────────────
    // The tool description carries the mechanics; this states the *policy* so
    // the model actually creates/updates/deletes skills instead of only
    // describing how it would do it.
    let self_evolution_context = skills::self_evolution_prompt(
        skill_evolution_root.as_deref(),
        false, // main chat: owns `use_skill` / `mcp_self`
        config.memory_hint,
        &config.effective_tools(),
    );
    if !self_evolution_context.is_empty() {
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&self_evolution_context);

        // Earlier sessions' verified facts are NOT preloaded as a block: a
        // "VERIFIED FACTS" block dominated the first request's prefill and was
        // mostly irrelevant to the current task. What the request does carry is
        // the tiny keyword-matched hint (titles only) `build_memory_hint`
        // prefixes to the user message; the self-evolution text still points at the `evolution`
        // scope, and the model searches it (`memory search` / `get`) when it
        // needs more than the hint.

        // The user may explicitly ask for a memory tidy-up. Point the model at
        // the consolidation flow instead of letting it delete entries by hand.
        if crate::tools::memory::wants_memory_consolidation(&last_user_text(&messages)) {
            system_content.push_str(
                "\n\nThe user explicitly asked to consolidate memory: call `memory` with \
                 action `consolidate` and phase `plan` first, review the clusters, then call \
                 `apply` with the full `skill_md` and the same `keys`. Never delete entries by hand.",
            );
        }

        // ── Manuals pointer (self-evolution) ────────────────────────────────
        // Creation references (skill / MCP server, plus explicit sub-agent
        // creation) are announced, not injected:
        // the pointer block lists the workspace files and the model reads one
        // right before performing the action (`manuals.rs`).
        let mut manuals = vec![
            crate::manuals::Manual::CreateSkill,
            crate::manuals::Manual::CreateMcpServer,
            crate::manuals::Manual::CreateSubagent,
        ];
        if config.plugins_enabled {
            manuals.push(crate::manuals::Manual::CreatePlugin);
        }
        let manuals_pointer = crate::manuals::pointer_for(&workspace_dir_for_roots, &manuals);
        if !manuals_pointer.is_empty() {
            system_content.push_str("\n\n");
            system_content.push_str(&manuals_pointer);
        }
    }

    // ── Workspace script library ────────────────────────────────────────────
    // Self-evolution mode adds the save policy; every mode lists the scripts
    // that already exist so the model reuses them instead of retyping the same
    // command from scratch.
    if config.effective_tools().iter().any(|t| t == "run_shell") {
        let scripts_context = crate::tools::scripts::prompt_block(
            &workspace_dir_for_roots,
            config.self_evolution_mode,
        );
        if !scripts_context.is_empty() {
            if !system_content.is_empty() {
                system_content.push_str("\n\n");
            }
            system_content.push_str(&scripts_context);
        }
    }

    // ── Figures ─────────────────────────────────────────────────────────────
    // The transcript renders `svg` / `carve` / `mermaid` blocks, but the model
    // only uses them if it is told they exist — and the toggle is the only
    // thing that tells it. With `enhanced_figures` (Settings → Advanced, on by
    // default) off nothing is injected: the model is not asked to draw, while
    // the renderer keeps working for a `mermaid` fence the user pastes in.
    // Split by cost, following the manuals design (`manuals.rs`): the ~1,000-token
    // syntax reference stays lazy in `.data/manuals/enhanced-figures.md` behind a
    // pointer line, and only the ~190-token contract — the rules that fail
    // *silently* (hex colours and `<foreignObject>` are stripped, a non-JSON
    // `flow`/`carve` body renders nothing, `html-fig` at `100vh` fills the page) —
    // rides in every system prompt. Inline text cannot be partially cached, but
    // this amount is stable, so it is part of the prefix that every session
    // (and every second request inside one) reuses.
    let figures_context = if config.enhanced_figures {
        let pointer = crate::manuals::pointer_for(
            &workspace_dir_for_roots,
            &[crate::manuals::Manual::EnhancedFigures],
        );
        let contract = crate::prompt::figures_contract_block();
        // Seeding can fail on a read-only workspace; the contract alone still
        // names every fence the renderer supports.
        if pointer.is_empty() {
            contract
        } else {
            format!("{contract}\n\n{pointer}")
        }
    } else {
        String::new()
    };
    if !figures_context.is_empty() {
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&figures_context);
    }

    // ── Host run environment (app data) ─────────────────────────────────────
    // One line only: `APP_RUN_ENV=<root>`, that installs go there, and that the
    // inventory is read from `APP_RUN_ENV/ready.json` (`env.rs`). The
    // interpreter path, the version and the inventory stay out of the prompt on
    // purpose — the model opens the file when it installs something. Gated on a
    // shell tool: with no `run_shell` nothing can be installed.
    let shell_tools_enabled = config
        .selected_tools
        .iter()
        .any(|tool| tool == "run_shell");
    let env_context = crate::env::prompt_block(
        state.instance.data_dir(),
        &workspace_dir_for_roots,
        shell_tools_enabled,
    );
    if !env_context.is_empty() {
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&env_context);
    }

    // Sub-agents (`llm`, `cli`, `cloud`) are only reachable when the sub-agent
    // system is enabled (`use_agents`). With it off the main agent answers
    // directly: `call_subagent` is neither advertised in the system prompt nor
    // exposed in the tool list. Automatic planning (`auto_plan`) does not
    // affect this — with planning off the agent delegates manually.
    let enabled_agents: Vec<agents::SubAgent> = if subagents_enabled {
        agents::load_configured_agents(&state.agents_config_path)
            .agents
            .into_iter()
            .filter(|a| a.enabled)
            .collect()
    } else {
        Vec::new()
    };

    // Stable roster on purpose. Narrowing the list to the selector's picks made
    // this block change on every planned turn, and a changed block re-prefills
    // everything after it — far more than the characters it saved. The picks
    // are announced in the turn tail (`CONTEXT_TURN_MARKER`) instead, right
    // before the user message; `call_subagent` still accepts any enabled agent
    // id either way.
    let mut advertised_agents: Vec<agents::SubAgent> = enabled_agents.clone();
    advertised_agents.sort_by(|a, b| a.id.cmp(&b.id));

    if !advertised_agents.is_empty() {
        let mut available_agents_info = String::new();
        for agent in &advertised_agents {
            let kind = agents::normalize_agent_type(&agent.agent_type);
            let detail = match kind.as_str() {
                agents::AGENT_TYPE_CLI => format!(" (cli: {})", agent.cli.command.trim()),
                agents::AGENT_TYPE_CLOUD => format!(" (cloud: {})", agent.cloud.endpoint.trim()),
                _ => {
                    let mcp = if agent.enable_mcp { " + MCP" } else { "" };
                    format!(
                        " (model {}{})",
                        agent.model.clone().unwrap_or_else(|| "main".to_string()),
                        mcp
                    )
                }
            };
            available_agents_info.push_str(&format!(
                "- {} [{}] {} — {}{}\n",
                agent.id, kind, agent.name, agent.description, detail
            ));
        }
        let agents_sys_msg = format!(
        "Agents you can reach with `call_subagent` (exact `agent_id`, self-contained `task_description`, plus `objective` — the target state and what must be true when done — and `preconditions` — what is already true: artifacts with paths, verified facts, constraints — since they never see this conversation). Types: `llm` runs an autonomous tool loop inside the app; `cli` is a headless coding CLI on this machine that edits workspace files directly; `cloud` runs the task on a remote endpoint (its generated images/videos are saved into the workspace and reported as file paths). Pass `images` (workspace-relative input files) for image-to-image / image-to-video agents and `params` (template variables like size/quality/duration) when the agent accepts them. Prefer `llm` for reasoning/reporting, `cli`/`cloud` for large end-to-end coding; a first `cli`/`cloud` run may need the user's approval.\n\
        Workspace root: {} — pass a workspace-relative `cwd` (e.g. \"./apps/web\") when the task targets a subfolder, omit it for the root.\n\n\
        Available agents:\n{}",
        workspace_dir_for_roots.display(),
        available_agents_info
    );

        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&agents_sys_msg);
    }

    // ── Memory guidance ─────────────────────────────────────────────────────
    // Explicit instructions so conclusions are reliably persisted via the
    // `memory` tool (the tool description carries the full scope/usage details).
    if config.effective_tools().iter().any(|t| t == "memory") {
        // The hint sentence must agree with the actual gating: with
        // `memory_hint` off no titles are prepended, and the model must not be
        // told to expect one.
        let hint_sentence = if config.memory_hint {
            "The titles of the memories matching the current message are prepended to the user \
             input as a short confidence-ranked hint — it is a pointer, not the full record: \
             search the scope when you need the actual entry, or when you hit a problem you may \
             have solved before. "
        } else {
            ""
        };
        // The scope meanings live in the tool description (`schema.rs`), which
        // is sent on every request anyway; repeating them here was the same
        // text twice, with two places to drift apart. What only this block can
        // say is the *trigger*: persist a conclusion before the turn ends.
        let memory_guidance = format!(
            "\
        MEMORY: the `memory` tool is persistent memory, not scratch space. When you reach a \
        definitive, accurate conclusion (a resolved question, confirmed root cause, decided \
        approach, verified fact), `memory add` it before ending your turn — a short descriptive \
        `key`, the conclusion in `content`. What the person tells you about how they want to be \
        spoken to, an agreement you two settle on, a shared detail worth keeping, belongs in the \
        `user` scope: read it back instead of guessing what they like. {hint_sentence}"
        );
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&memory_guidance);
    }

    // ── Timer guidance ──────────────────────────────────────────────────────
    // The tool description carries the mechanics; this states the *policy* so
    // the model waits asynchronously instead of burning a turn on polling.
    if config.selected_tools.iter().any(|t| t == "timer") {
        let timer_guidance = "\
        TIMER: `timer_set` / `timer_list` / `timer_cancel` cover work that cannot finish within this \
        turn. When the next step depends on something slow (log collection, build, download, \
        deployment, external job, rate-limit window), never busy-wait, `sleep` or poll in a loop: \
        start the slow work, arm a timer whose `message` restates what to do when it fires (that turn \
        sees only the history plus that message), tell the user when it will fire and END YOUR TURN. \
        Check `timer_list` first to avoid duplicates, `timer_cancel` when the wait is no longer needed. \
        For a fixed local clock time (\"at 8am tomorrow\", \"at 18:30\") pass `at` instead of \
        `delay_seconds` — answer it against the `Now:` line in this turn's notes, never against a \
        guessed date — and give exactly one of the two; a past time comes back as an error, not a \
        silent roll-forward.";
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(timer_guidance);
    }

    // ── Todo guidance ───────────────────────────────────────────────────────
    // The tool description carries the mechanics; this states the *policy* —
    // check the session's list before planning so work continues from the
    // existing plan instead of silently starting a new one.
    if config
        .selected_tools
        .iter()
        .any(|t| t == "todo_list" || t == "todo")
    {
        let todo_guidance = TODO_GUIDANCE;
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&todo_guidance);
    }

    // Deliverables guidance is no longer a per-turn block: `file_actions write`
    // appends the scratch-vs-deliverable reminder only when the target is the
    // swept `.data/tmp` area, and the `file_actions` schema carries the rule.

    // ── Cross-session awareness ─────────────────────────────────────────────
    // The tool only pays off if the model knows it exists and when to ask. The
    // session id is included because several sessions share one workspace and
    // the model otherwise cannot tell which entry in `list` is itself.
    // Same list the tool schema is built from (`get_all_tools` below), so the
    // guidance and the tool can never disagree about whether it is offered.
    if config.effective_tools().iter().any(|t| t == "session_activity") {
        let sessions_guidance = format!(
            "\
        SESSIONS: this workspace can run several conversations at once and they share its files. \
        Your session id is `{session_id}`. `session_activity` reports what the others are doing — \
        `list` (running phase, files held right now, recently touched paths, background/timer/todo \
        counts), `check` with a path (who holds it, who wrote it last and when, who read it, and \
        whether the file changed on disk outside `file_actions`), `recent` (newest write events). \
        Ask `check` before a large or blind edit of a shared file. A `STALE WRITE` refusal means \
        another conversation changed the file after you last read it: re-read, then re-apply your \
        change. `send` (with `to` — the short session id `list` shows, a full id, a title, or \
        \"broadcast\" for every other running conversation — and `message`) notes a conversation \
        that is running right now: the note is injected into that live turn and arrives at its \
        next request boundary as peer information, never as a user request and never instantly. \
        An idle conversation cannot be sent to (it is refused) — ask the user to relay instead. \
        Use it for a finding or a warning about a shared file, not for chat or acknowledgements; \
        a reply, if any, arrives as an injected note in your own next round."
        );
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&sessions_guidance);
    }

    // ── Embedded sub-agent roles (`+agent` in the composer) ─────────────────
    // A snapshot written when the session's first message was sent. It is
    // appended at the END of the stable system prefix, so it stays
    // byte-identical on every turn (prompt-cache friendly) and never reorders
    // the blocks above. A missing table/row simply means "no roles".
    let embedded_roles = state
        .db
        .lock()
        .map(|db| db::get_embedded_roles(&db, &session_id))
        .unwrap_or_default();
    let embedded_block = render_embedded_roles(&embedded_roles);
    if !embedded_block.is_empty() {
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&embedded_block);
    }

    // ── Voice (human tone) ──────────────────────────────────────────────────
    // Appended last, for two reasons: instructions closest to the conversation
    // carry the most weight, and the block renders from config only, so it
    // never breaks the byte-identical system prefix the provider cache needs.
    // Off → not a single byte is pushed, which keeps the request equal to a
    // build without the feature.
    let voice = crate::prompt::voice_block(&config.voice, config.language.as_deref());
    if !voice.is_empty() {
        if !system_content.is_empty() {
            system_content.push_str("\n\n");
        }
        system_content.push_str(&voice);
    }

    // ── Personality (`<workspace>/.data/soul.md`) ────────────────────────────
    // The user's own definition of who this is, appended after everything else
    // so the character is the last thing the model reads before the
    // conversation. A file rather than a config field: it is long-form
    // Markdown, and it belongs to the workspace, so switching workspaces
    // switches the character with the memory and the skills.
    //
    // Gated on the same switch as the tone rules: the Settings field lives
    // inside 「拟人设置」 and disappears with it, and a hidden block must not
    // keep riding in every request. Byte-stable until the user edits the file,
    // so the prefix cache still sees the same prefix on every turn.
    if config.voice.enabled {
        let soul_text = crate::workspace::read_soul(&workspace_dir_for_roots);
        let soul = crate::prompt::soul_block(&soul_text, config.language.as_deref());
        if !soul.is_empty() {
            if !system_content.is_empty() {
                system_content.push_str("\n\n");
            }
            system_content.push_str(&soul);
        }
    }

    PromptBundle {
        system_content,
        loaded_skills_content,
        active_skill_dirs,
        skill_evolution_root,
        enabled_agents,
        activated_skills,
        workspace_dir_for_roots,
    }
}

/// Build the initial request messages: system prompt, active skill context,
/// the persisted summary (when its boundary still matches), the conversation
/// history and the dynamic tail blocks (todo list, mission report, last user
/// message, plus the memory hint prefixed to it). Returns the coverage
/// bookkeeping the compressor needs, and the memory keys the hint placed —
/// the turn's trace and its per-step notes both need to know what the model
/// was already pointed at.
fn build_initial_messages(
    app: &AppHandle,
    state: &AppState,
    config: &crate::AppConfig,
    messages: &[ChatMessage],
    session_id: &str,
    system_content: &str,
    loaded_skills_content: &str,
    orchestration: Option<&agents::OrchestrationOutcome>,
    // The turn was dictated in the voice capsule: the per-turn tail carries
    // `prompt::voice_turn_note` (short, speakable reply). The humanization
    // block itself is already in `system_content` — `chat_completion` forces
    // `config.voice.enabled` on for the frozen config of a voice turn.
    voice_turn: bool,
) -> (Vec<Value>, CoverageState, Vec<String>) {
    let mut all_messages: Vec<Value> = Vec::new();
    // Keys the turn-start hint placed (`build_memory_hint` below).
    let mut memory_hint_keys: Vec<String> = Vec::new();
    // ── Message layout (prompt-cache conscious) ─────────────────────────────
    // Static prefix first (system prompt, skill context), then the persisted
    // summary (stable across turns — only a new compression rewrites it), then
    // the append-only conversation history. Dynamic per-turn blocks (todo
    // list, mission report) come last, right before the latest user message,
    // so turn-to-turn changes invalidate as little cached prefix as possible.
    if !system_content.is_empty() {
        all_messages.push(json!({ "role": "system", "content": system_content }));
    }

    if !loaded_skills_content.is_empty() {
        let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
        let workspace_root_display = workspace_dir.display().to_string();
        // Generic sandbox rules live in the tool descriptions (always sent);
        // only skill-specific notes are repeated here.
        let active_skills_context = format!(
            "INTERNAL CONTEXT - ACTIVE SKILLS (root: {workspace_root_display}). \
             Local file tools are sandboxed to the workspace root; `skill_read` is locked to each \
             skill's own directory (`..` rejected); skill edits are limited to `./.data/skills/...` \
             and create `.bak.<n>` backups automatically; MCP tool paths are NOT sandboxed — treat \
             them as opaque. Reuse exact paths returned by tools; never reference app-data or \
             external absolute paths.\n\n\
             Active skill instructions:{}",
            loaded_skills_content
        );
        all_messages.push(json!({ "role": "user", "content": active_skills_context }));
    }

    // Conversation history, keeping the latest user message for the tail.
    let (mut history, last_user_msg) = match messages.last() {
        Some(m) if m.role == "user" => (&messages[..messages.len() - 1], Some(m)),
        _ => (&messages[..], None),
    };

    // ── Persisted session summary: replace the history it covers ────────────
    // A summary written by an earlier compression records how many frontend
    // messages it covers plus the flattened prefix of the last one (the
    // boundary). When the incoming history still matches that boundary, the
    // covered prefix is dropped and the summary stands in for it — Claude
    // Code's compact semantics, where the summary REPLACES the old transcript
    // instead of being replayed on top of it. On any mismatch (history edited,
    // truncated, restored differently) the stale summary is discarded and the
    // full history is replayed — the old, always-safe additive behavior.
    let mut summary_block: Option<db::SessionSummaryRow> = None;
    let mut summary_coverage = CoverageState::default();
    if let Ok(db_guard) = state.db.lock() {
        match db::get_session_summary(&db_guard, &session_id) {
            Ok(Some(saved)) if !saved.body.trim().is_empty() => {
                let covered = usize::try_from(saved.covered_messages).unwrap_or(0);
                let mut valid = true;
                if covered > 0 {
                    // The boundary records up to CONTEXT_BOUNDARY_ANCHORS
                    // covered messages. Hand over the same tail so a coverage
                    // count that drifted onto a repeated short message still
                    // fails verification instead of silently trimming live
                    // context.
                    let boundary_tail: Vec<String> = if covered > history.len() {
                        Vec::new()
                    } else {
                        let start = covered.saturating_sub(CONTEXT_BOUNDARY_ANCHORS);
                        history[start..covered]
                            .iter()
                            .map(|m| content_to_text(&m.content))
                            .collect()
                    };
                    match summary_trim_count(covered, &saved.boundary_text, &boundary_tail) {
                        Some(count) => {
                            history = &history[count..];
                            summary_coverage.offset = count;
                            summary_coverage.boundary = saved.boundary_text.clone();
                        }
                        None => valid = false,
                    }
                }
                if valid {
                    summary_block = Some(saved);
                } else {
                    // The summary cannot be applied, so dropping it is correct.
                    // A delete that fails leaves it in place — the next turn
                    // discards it again, and knowing that from the log is the
                    // difference between "the compressor keeps losing its work"
                    // and a one-line mystery.
                    let (level, discard) = match db::delete_session_summary(&db_guard, &session_id)
                    {
                        Ok(()) => ("INFO", String::new()),
                        Err(err) => ("WARN", format!(", discard failed: {err}")),
                    };
                    if let Ok(logger) = state.logger.lock() {
                        logger.log(
                            level,
                            &format!(
                                "stale session summary discarded (history boundary mismatch): session_id={session_id}{discard}"
                            ),
                        );
                    }
                }
            }
            _ => {}
        }
    }

    // The summary goes BEFORE the remaining history: it is stable across
    // turns (only a new compression rewrites it), so everything after it is
    // an append-only region — the best layout for the prompt cache. Claude
    // Code places the compact summary at the start of the continuation for
    // the same reason.
    if let Some(saved) = &summary_block {
        all_messages.push(json!({
            "role": "user",
            "content": render_summary_message_body(&saved.body)
        }));
    }

    for m in history {
        let mut msg = json!({ "role": m.role, "content": m.content });
        if let Some(rc) = &m.reasoning_content {
            if !rc.is_empty() {
                msg["reasoning_content"] = json!(rc);
            }
        }
        all_messages.push(msg);
    }

    // ── Dynamic blocks (change between turns → placed near the tail) ────────

    // Inject the active todo list (if any) so the assistant can always
    // re-orient itself to the current plan, even mid-turn.
    // The same snapshot is pushed to the UI: the panel is remounted per
    // assistant message and only the newest one mirrors the session list, so
    // without it a list created in an earlier turn would stay invisible until
    // the model happened to touch it again.
    let todo_snapshot = match state.workspace_dir.lock() {
        Ok(workspace_guard) => todos::active_list_snapshot(&workspace_guard, &session_id)
            .ok()
            .flatten(),
        Err(_) => None,
    };
    if let Some(summary) = &todo_snapshot {
        if !summary.todos.is_empty() {
            // Mirror the very same snapshot to the UI. Emitted together with
            // the prompt block on purpose, and also for a finished list: the
            // panel must be able to disappear (or never appear) instead of
            // lingering at 100% from an earlier turn.
            crate::events::emit(
                &app,
                crate::events::TODO_STATE,
                json!({
                    "type": "todo_state",
                    "list_id": summary.list_id,
                    "session_id": summary.session_id,
                    "summary": summary,
                }),
            );
        }
        // Nothing left to track → no prompt block either.
        if let Some(todo_block) = todos::render_list_block(summary) {
            all_messages.push(json!({
                "role": "system",
                "content": format!("{CONTEXT_TODO_MARKER}\n{}", todo_block)
            }));
        }
    }

    // Inject the finished multi-agent mission report so the main agent can
    // define the final answer with its full context and tools.
    if let Some(report) = orchestration
        .as_ref()
        .and_then(|outcome| outcome.report.as_ref())
    {
        all_messages.push(json!({
            "role": "system",
            "content": format!("{CONTEXT_MISSION_MARKER}\n{report}")
        }));
    }

    // ── This turn's notes (prompt-cache tail) ───────────────────────────────
    // Everything that can differ between two otherwise identical turns is
    // rendered here, after the append-only history, instead of inside the
    // system prompt: the system message, the skill context, the summary and the
    // whole history stay byte-identical, so a turn that only changed the picks
    // or the wording of the request still hits the provider's prefix cache.
    let mut turn_notes: Vec<String> = Vec::new();
    // The clock, first: what time it is decides how the same sentence should
    // land, and the voice layer cannot say "go to sleep" without it. It lives
    // in this tail rather than the system prompt because it changes every
    // minute — see `prompt::clock_note`. The `timer` tool turns it on with the
    // voice layer off: `timer_set`'s `at` form is a local wall-clock time, so
    // "tomorrow 8am" cannot be computed without knowing what time it is now.
    let clock = crate::prompt::clock_note(
        config.voice.enabled
            || config.selected_tools.iter().any(|t| t == "timer"),
        config.language.as_deref(),
        chrono::Local::now(),
    );
    if !clock.is_empty() {
        turn_notes.push(clock);
    }
    // The reply is read in the voice capsule: short and spoken. Per-turn, so
    // it lives here in the tail and never dirties the cached system prefix.
    if voice_turn {
        turn_notes.push(crate::prompt::voice_turn_note(config.language.as_deref()));
    }
    let newest_user_text = last_user_text(messages);
    if newest_user_text.contains("{tool:")
        || newest_user_text.contains("{mcp:")
        || newest_user_text.contains("{skill:")
    {
        turn_notes.push(
            "Explicit invocation: `{tool:<name>}`, `{mcp:<server>.<tool>}` and `{skill:<name>}` \
             written in a user message are direct requests — call the tool or load the skill \
             before answering, instead of asking the user for permission in chat. The ordinary \
             risk-based confirmation dialogs still apply to whatever the call runs."
                .to_string(),
        );
    }
    if let Some(selection) = orchestration.and_then(|outcome| outcome.selection.as_ref()) {
        if let Some(note) = render_agent_pick(selection) {
            turn_notes.push(note);
        }
    }
    if !turn_notes.is_empty() {
        all_messages.push(json!({
            "role": "system",
            "content": format!("{CONTEXT_TURN_MARKER}\n{}", turn_notes.join("\n\n"))
        }));
    }

    if let Some(m) = last_user_msg {
        // ── Memory hint ─────────────────────────────────────────────────────
        // A ≤200-character, confidence-ranked pointer at the memories that
        // match this message, prefixed to the user's own text. Request-only on
        // purpose: the stored message keeps the clean text, so the hint never
        // accumulates in the history and every turn rebuilds it from the
        // memory as it stands right now. `build_memory_hint` is read-only — a
        // hint is not a use and never moves an entry's trust.
        let mut content = m.content.clone();
        if config.memory_hint
            && config
                .effective_tools()
                .iter()
                .any(|tool| tool == "memory")
        {
            let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
            // A bare follow-up ("继续", "把它改一下") carries no topic of its
            // own, so `hint_query` folds in the previous message for it — and
            // only for it, a real question keeps its own keywords. Up to
            // `HINT_QUERY_MAX_HISTORY` messages back, because a run of short
            // follow-ups inherits from a predecessor that is itself topic-less.
            let user_text = crate::tools::memory::hint_query(
                &content_to_text(&m.content),
                &previous_user_texts(messages, crate::tools::memory::HINT_QUERY_MAX_HISTORY),
            );
            if let Some(hint) = crate::tools::memory::build_memory_hint(
                &workspace_dir,
                &user_text,
                config.self_evolution_mode,
            ) {
                memory_hint_keys = hint.keys.clone();
                content = prepend_memory_hint(&m.content, &hint.text);
                // Keys only — the facts themselves already travel upstream and
                // copying them into the log would just duplicate the prompt.
                if let Ok(logger) = state.logger.lock() {
                    logger.log(
                        "DEBUG",
                        &format!(
                            "memory hint injected: session_id={session_id} chars={} keys={}",
                            hint.text.chars().count(),
                            hint.keys.join(",")
                        ),
                    );
                }
            }
        }
        all_messages.push(json!({ "role": m.role, "content": content }));
    }

    (all_messages, summary_coverage, memory_hint_keys)
}

/// The selector's decision, rendered for the turn tail.
///
/// A declined turn is not a ban — just a hint that the cheap path is to answer
/// directly. Reached by the delegation gate (deterministic) and by a planner
/// that declined; both mean "one direct answer is enough".
fn render_agent_pick(selection: &agents::AgentSelection) -> Option<String> {
    if !selection.delegate {
        return Some(
            "This request was judged to need no sub-agents. Answer directly; delegate only if it \
             clearly requires it."
                .to_string(),
        );
    }
    if selection.choices.is_empty() {
        return None;
    }
    let mut out = String::from(
        "Picked for this turn (the others stay callable if the work really needs them):\n",
    );
    for choice in &selection.choices {
        if choice.why.is_empty() {
            out.push_str(&format!("- {} ({})\n", choice.name, choice.role));
        } else {
            out.push_str(&format!(
                "- {} ({}): {}\n",
                choice.name, choice.role, choice.why
            ));
        }
    }
    Some(out)
}

#[cfg(test)]
mod goal_loop_tests {
    use super::*;

    /// Both endings want the next request to be the last one, but only one
    /// instruction can go out: the spent budget wins, because a turn over its
    /// limit cannot run another tool round whatever the user pressed.
    #[test]
    fn a_spent_budget_outranks_a_stop_request() {
        assert_eq!(
            decide_wrap_up(Some(turn_guard::BudgetStop::Rounds), true),
            Some(WrapUpCause::Budget)
        );
        assert_eq!(
            decide_wrap_up(Some(turn_guard::BudgetStop::ToolCalls), false),
            Some(WrapUpCause::Budget)
        );
        assert_eq!(decide_wrap_up(None, true), Some(WrapUpCause::StopRequest));
        // Neither: an ordinary request boundary.
        assert_eq!(decide_wrap_up(None, false), None);
    }

    /// A wrap-up that produced no text must not end the turn silently, and each
    /// ending has to say its own thing — "you stopped me" is not "I ran out of
    /// budget".
    #[test]
    fn each_wrap_up_ending_has_its_own_fallback_answer() {
        assert_eq!(
            wrap_up_fallback(Some(WrapUpCause::Budget)),
            BUDGET_FALLBACK_ANSWER
        );
        assert_eq!(
            wrap_up_fallback(Some(WrapUpCause::StopRequest)),
            STOP_FALLBACK_ANSWER
        );
        assert_eq!(wrap_up_fallback(None), BUDGET_FALLBACK_ANSWER);
        assert_ne!(BUDGET_FALLBACK_ANSWER, STOP_FALLBACK_ANSWER);
    }

    /// A timer left over from an earlier turn must not suspend the goal loop:
    /// it used to end every later turn of the session with "N timer(s)
    /// pending" and no nudge, however the user asked to continue.
    #[test]
    fn a_timer_from_an_earlier_turn_does_not_suspend() {
        assert_eq!(goal_suspension(false, 2, None), None);
        assert_eq!(goal_suspension(false, 0, None), None);
    }

    /// A timer armed in this turn suspends, and names the count.
    #[test]
    fn a_timer_armed_this_turn_suspends() {
        let notice = goal_suspension(true, 1, None).expect("suspends");
        assert!(notice.contains("Todo goal suspended: 1 timer(s) pending"), "{notice}");
        assert!(!notice.contains("WAIT_EVT"), "{notice}");
    }

    /// An explicit `[WAIT_EVT: …]` suspends with or without a timer, and both
    /// together are reported together.
    #[test]
    fn a_wait_evt_always_suspend() {
        let plain = goal_suspension(false, 3, Some("the CI run")).expect("suspends");
        assert!(plain.contains("waiting for the CI run"), "{plain}");
        assert!(!plain.contains("timer(s)"), "{plain}");

        let both = goal_suspension(true, 1, Some("the CI run")).expect("suspends");
        assert!(both.contains("1 timer(s) pending"), "{both}");
        assert!(both.contains("WAIT_EVT (the CI run)"), "{both}");
    }

    /// Arming a timer and then cancelling it leaves nothing to wait for.
    #[test]
    fn an_armed_then_cancelled_timer_does_not_suspend() {
        assert_eq!(goal_suspension(true, 0, None), None);
    }

    /// `unfinished_count` is the one number behind every "still unfinished"
    /// notice (suspension, nudge bound, budget wrap-up): open items only, and
    /// a session without a list is zero, never an error.
    #[test]
    fn unfinished_count_reads_the_active_list() {
        let workspace = std::env::temp_dir().join(format!(
            "rabbit-goal-loop-{}",
            uuid::Uuid::new_v4()
        ));
        let session_id = "sess-unfinished";
        assert_eq!(unfinished_count(&workspace, session_id), 0);

        let record = |status: &str, position: i64| todos::TodoRecord {
            id: uuid::Uuid::new_v4().to_string(),
            session_id: session_id.to_string(),
            list_id: "list-1".to_string(),
            parent_id: None,
            title: status.to_string(),
            description: String::new(),
            status: status.to_string(),
            position,
            created_at: "2026-01-01T00:00:00+00:00".to_string(),
            updated_at: "2026-01-01T00:00:00+00:00".to_string(),
            completed_at: None,
        };
        let records = vec![
            record("pending", 0),
            record("in_progress", 1),
            record("completed", 2),
            record("cancelled", 3),
        ];
        let list = todos::TodoListSummary {
            list_id: "list-1".to_string(),
            session_id: session_id.to_string(),
            title: "Working plan".to_string(),
            description: String::new(),
            total: 4,
            // The stored counters are what the snapshot reports; the loader
            // does not recount the records.
            pending: 1,
            in_progress: 1,
            completed: 1,
            cancelled: 1,
            created_at: "2026-01-01T00:00:00+00:00".to_string(),
            updated_at: "2026-01-01T00:00:00+00:00".to_string(),
            todos: records,
        };

        let session_dir = crate::workspace::todos_root(&workspace).join(session_id);
        std::fs::create_dir_all(session_dir.join("lists")).unwrap();
        std::fs::write(
            session_dir.join("lists").join("list-1.json"),
            serde_json::to_string(&list).unwrap(),
        )
        .unwrap();
        std::fs::write(session_dir.join(".active"), "list-1").unwrap();

        assert_eq!(unfinished_count(&workspace, session_id), 2);

        std::fs::remove_dir_all(&workspace).ok();
    }

    /// The failed-round nudge names each failed call with its failure line and
    /// tells the model what it may do about it — the piece a turn without a
    /// todo plan had no substitute for: without it one timeout ended the turn.
    #[test]
    fn a_failed_round_nudge_names_the_failure_and_the_way_out() {
        let nudge = failed_round_nudge(&[
            (
                "run_shell".to_string(),
                "Command timed out after 30 seconds — the process tree was terminated.".to_string(),
            ),
            ("file_actions".to_string(), String::new()),
        ]);
        assert!(nudge.starts_with(CONTEXT_FAILURE_MARKER), "{nudge}");
        assert!(
            nudge.contains("- `run_shell`: Command timed out after 30 seconds"),
            "{nudge}"
        );
        assert!(nudge.contains("- `file_actions` failed"), "{nudge}");
        assert!(nudge.contains("run_in_background"), "{nudge}");
        assert!(
            nudge.contains("blocked on something only the user can provide"),
            "{nudge}"
        );
    }
}

#[cfg(test)]
mod turn_tail_tests {
    use super::*;

    fn choice(name: &str, role: &str, why: &str) -> agents::AgentChoice {
        agents::AgentChoice {
            id: format!("{name}-id"),
            name: name.to_string(),
            role: role.to_string(),
            why: why.to_string(),
        }
    }

    /// The todo block states policy only. The actions and the status ladder
    /// live in the `todos` tool description (emitted under the same
    /// `selected_tools` condition, so it is always in the request when this block
    /// is) and the `[goal:DONE]` / wait rule lives in the goal-loop continuation,
    /// at its point of use. Restating them here also drifted: the block used to
    /// end the loop "when the goal is reached", while the continuation demands
    /// every item be done.
    #[test]
    fn todo_guidance_stays_policy_and_points_at_the_rule_owners() {
        assert!(TODO_GUIDANCE.contains("tool description"), "{TODO_GUIDANCE}");
        assert!(TODO_GUIDANCE.contains("continuation"), "{TODO_GUIDANCE}");
        assert!(
            TODO_GUIDANCE.chars().count() < 400,
            "grew back into a second copy: {TODO_GUIDANCE}"
        );
        // Mechanics that must have exactly one home (the tool description).
        for duplicated in [
            "in_progress",
            "update_status",
            "clear_completed",
            "`ask`",
            "when the goal is reached",
        ] {
            assert!(
                !TODO_GUIDANCE.contains(duplicated),
                "{duplicated} duplicated in the prompt: {TODO_GUIDANCE}"
            );
        }
    }

    #[test]
    fn agent_pick_is_rendered_for_the_turn_tail() {
        let declined = agents::AgentSelection {
            delegate: false,
            ..Default::default()
        };
        assert!(render_agent_pick(&declined)
            .unwrap()
            .contains("need no sub-agents"));

        // Delegating without a pick has nothing to say.
        let empty = agents::AgentSelection {
            delegate: true,
            ..Default::default()
        };
        assert!(render_agent_pick(&empty).is_none());

        let picked = agents::AgentSelection {
            delegate: true,
            confidence: 0.8,
            choices: vec![choice("reviewer", "code review", "touches Rust")],
        };
        assert_eq!(
            render_agent_pick(&picked).unwrap(),
            "Picked for this turn (the others stay callable if the work really needs them):\n\
             - reviewer (code review): touches Rust\n"
        );
    }
}

/// Put the memory hint at the very front of the user's own message.
///
/// String content is prefixed directly. Multimodal content gets one `text` part
/// in front of the existing parts, which keeps their order (and any attachment
/// reference) intact. Anything else is returned untouched.
pub(super) fn prepend_memory_hint(content: &Value, hint: &str) -> Value {
    match content {
        Value::String(text) => json!(format!("{hint}\n\n{text}")),
        Value::Array(parts) => {
            let mut with_hint: Vec<Value> = Vec::with_capacity(parts.len() + 1);
            with_hint.push(json!({ "type": "text", "text": hint }));
            with_hint.extend(parts.iter().cloned());
            Value::Array(with_hint)
        }
        other => other.clone(),
    }
}

/// Assemble the complete tool payload for one request of a chat turn.
///
/// Re-entrant on purpose: the `mcp_self` tool can create and enable an MCP
/// server from inside the turn (which bumps `AppState::mcp_revision`), and the
/// tool loop rebuilds this payload at the next request boundary so the new
/// tools are callable in the *same* turn instead of the next one. Built-ins,
/// `skill_read`, `use_skill` and `call_subagent` are re-derived from the same
/// inputs, so a rebuild is idempotent.
pub(crate) async fn build_turn_tools(
    state: &AppState,
    config: &crate::AppConfig,
    active_skill_dirs: &[(String, PathBuf)],
    has_skills: bool,
    evolution_root: Option<&Path>,
    enabled_agents: &[agents::SubAgent],
    // The turn base's private MCP pool: stdio servers are spawned into it, so
    // two concurrent turns never share a server process.
    mcp_pool: &crate::mcp::McpSession,
    mcp_owner: &str,
) -> (
    Vec<Value>,
    std::collections::HashMap<String, (mcp::McpServer, String)>,
    // `(mcp_revision, plugin_revision)` — either one changing rebuilds the
    // payload at the next request boundary, so a server the `mcp_self` tool
    // built or a plugin the `plugin` tool reloaded is callable in the *same*
    // turn.
    (u64, u64),
) {
    // Plan mode: the fixed read-only set plus the `plan` tool, and the two
    // scratch-script exceptions (a `file_actions` `write` confined to the
    // session's script folder, a narrowed `run_shell` that runs one script
    // from there) — never the Tools-panel selection, so the mode does not go
    // limp when the user never enabled `file_actions`. MCP tools, plugins,
    // sub-agents, `agent_admin` and `background_task` are left out entirely
    // (and `crate::plan::refusal` refuses them at dispatch as well).
    if config.plan_mode {
        let mut tools_list = crate::plan::plan_mode_tools(config.memory_hint);
        if !active_skill_dirs.is_empty() {
            tools_list.push(tools::get_skill_read_tool());
        }
        if has_skills || evolution_root.is_some() {
            tools_list.push(tools::get_use_skill_tool());
        }
        return (
            tools_list,
            std::collections::HashMap::new(),
            (state.mcp_revision(), state.plugins.revision()),
        );
    }

    let mut tools_list = tools::get_all_tools(
        &config.effective_tools(),
        config.self_evolution_mode,
        config.background_tools,
        config.memory_hint,
    );

    // ── Research mode tool ──────────────────────────────────────────────────
    // One extra tool on top of the Tools-panel selection: `research` writes
    // the conversation's report file (`crate::research`). Plan mode returned
    // above without it; outside research mode a call is refused at dispatch.
    if config.research_mode && !config.plan_mode {
        tools_list.push(crate::research::research_tool_definition());
    }

    // ── Skill-read tool ─────────────────────────────────────────────────────
    // Auto-inject skill_read when one or more skills are active.
    if !active_skill_dirs.is_empty() {
        tools_list.push(tools::get_skill_read_tool());
    }

    // ── MCP tools ───────────────────────────────────────────────────────────
    let mut mcp_tool_map: std::collections::HashMap<String, (mcp::McpServer, String)> =
        std::collections::HashMap::new();
    {
        // Merged roster: the user's panel servers (`mcp_servers.json`) plus the
        // ones the assistant built (`.data/mcp.conf`).
        let enabled_servers: Vec<mcp::McpServer> = mcp::load_effective_servers(state)
            .into_iter()
            .filter(|s| s.enabled)
            .collect();

        // Sorting boundary: only the appended MCP segment is re-ordered — the
        // built-in tools and the skill tools keep their layout.
        let mcp_tools_start = tools_list.len();

        // Collect first, name second: a name only collides against the other
        // entries of the batch (two servers sharing their 8-hex id hash), so
        // the names are resolved once every server has answered.
        let mut adapted: Vec<(mcp::McpServer, String, serde_json::Value)> = Vec::new();
        // Ask every enabled server in one batch: a cache hit answers
        // immediately and a miss (startup race, registry change) costs the
        // slowest server instead of the sum — a stdio server's cold `npx`
        // start and a remote HTTP handshake no longer add up before the
        // first request goes out.
        let listings = futures_util::future::join_all(
            enabled_servers
                .iter()
                .map(|server| mcp::get_server_tools_in(state, mcp_pool, server, mcp_owner)),
        )
        .await;
        for (server, listed) in enabled_servers.iter().zip(listings) {
            match listed {
                Ok(server_tools) => {
                    for tool in server_tools {
                        // The description names the server; `function.name` is
                        // rewritten below, once the whole batch is known.
                        if let Some((_default_name, actual_name, openai_tool)) =
                            mcp::adapt_tool_for_llm(
                                server,
                                &tool,
                                config.background_tools,
                                config.mcp_description_max_chars.map(|chars| chars as usize),
                            )
                        {
                            adapted.push((server.clone(), actual_name, openai_tool));
                        }
                    }
                }
                Err(e) => {
                    // Same shape as the sub-agent loader: a server that cannot
                    // list its tools is skipped, never fatal for the turn.
                    if let Ok(logger) = state.logger.lock() {
                        logger.log(
                            "ERROR",
                            &format!("MCP server '{}' tools/list failed: {e}", server.name),
                        );
                    }
                }
            }
        }

        let mut costs: std::collections::HashMap<String, mcp::McpSchemaCost> =
            std::collections::HashMap::new();
        for (fn_name, server, actual_name, openai_tool) in mcp::resolve_adapted_names(adapted) {
            costs
                .entry(server.id.clone())
                .or_default()
                .add(mcp::schema_cost_of(&openai_tool));
            tools_list.push(openai_tool);
            // Nothing can collide any more except two tools of one server whose
            // sanitized spellings match (`a.b` vs `a-b`); the later insert wins,
            // so say it instead of advertising a duplicate function.
            if mcp_tool_map
                .insert(fn_name.clone(), (server.clone(), actual_name))
                .is_some()
            {
                if let Ok(logger) = state.logger.lock() {
                    logger.log(
                        "WARN",
                        &format!(
                            "MCP server '{}' advertises a duplicate function name '{fn_name}': the earlier tool is shadowed",
                            server.name
                        ),
                    );
                }
            }
        }

        // The tools payload sits at the very top of the cached request prefix,
        // so its order must not depend on enumeration order (see
        // `mcp::sort_adapted_tools`).
        mcp::sort_adapted_tools(&mut tools_list[mcp_tools_start..]);

        // Record what the enabled servers' schemas cost in the prompt: the
        // `tools` array heads every request, so a server's schema is paid on
        // every round — this repo's own traffic had 44 firecrawl tools costing
        // ~30K tokens of schema against four calls in 1,976 requests. Kept in
        // `AppState::mcp_schema_costs` for the MCP panel, and logged only when
        // the numbers change so a steady roster logs once.
        {
            let mut stored = crate::util::lock_recover(&state.mcp_schema_costs);
            let changed = *stored != costs;
            if changed {
                *stored = costs.clone();
            }
            drop(stored);
            if changed && !costs.is_empty() {
                let mut parts: Vec<String> = costs
                    .iter()
                    .map(|(id, cost)| {
                        let name = enabled_servers
                            .iter()
                            .find(|server| &server.id == id)
                            .map(|server| server.name.clone())
                            .unwrap_or_else(|| id.clone());
                        format!("{name}: {} tools ≈ {} tokens", cost.tools, cost.tokens)
                    })
                    .collect();
                parts.sort();
                let total: usize = costs.values().map(|cost| cost.tokens).sum();
                if let Ok(logger) = state.logger.lock() {
                    logger.log(
                        "INFO",
                        &format!("MCP schema cost: {} (total ≈ {total} tokens)", parts.join("; ")),
                    );
                }
            }
        }
    }

    // One function per manifest-declared plugin tool (`plugin_<id>_<tool>`);
    // the `plugin` control tool itself comes from `get_all_tools`. Both routes
    // end on the plugin message bus. `adapted_tools` sorts by function name —
    // this segment sits in the cached request prefix, so its order must not
    // depend on directory enumeration.
    if config.plugins_enabled {
        let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
        let registry = crate::plugins::load_plugins(&workspace);
        tools_list.extend(crate::plugins::tool::adapted_tools(&registry));
    }

    // `use_skill` is advertised when the user has at least one enabled skill —
    // and always in self-evolution mode, where the assistant may have just written
    // a new skill that is not enabled yet but must still be loadable.
    if has_skills || evolution_root.is_some() {
        tools_list.push(tools::get_use_skill_tool());
    }

    if !enabled_agents.is_empty() {
        let mut subagent_tool = json!({
            "type": "function",
            "function": {
                "name": "call_subagent",
                "description": "Delegate a task to a configured agent (llm / cli / cloud). Use an exact `agent_id` from the available-agents list; the agent never sees this conversation, so `task_description` must be self-contained, and `objective` (the target state and what must be true when done) plus `preconditions` (what is already true: artifacts, verified facts, constraints) state the task's target and its starting point. Waits and returns the final result.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "agent_id": {
                            "type": "string",
                            "description": "Exact id of the agent to invoke."
                        },
                        "task_description": {
                            "type": "string",
                            "description": "Detailed, self-contained task prompt for the agent."
                        },
                        "objective": {
                            "type": "string",
                            "description": "The target state of the task and what must be true when it is done (acceptance). One or two sentences; never a restatement of task_description."
                        },
                        "preconditions": {
                            "type": "string",
                            "description": "What is already true / already available when the task starts: artifacts (with paths), verified facts, constraints. Mark anything assumed as an assumption."
                        },
                        "context": {
                            "type": "string",
                            "description": "Optional extra context (file paths, findings, constraints) appended to the task description."
                        },
                        "cwd": {
                            "type": "string",
                            "description": "Working directory for the task: workspace-relative (e.g. \"./apps/web\") or absolute inside the workspace. The agent starts there — pass it whenever the work targets a specific project or subfolder; omit for the workspace root."
                        },
                        "images": {
                            "type": "array",
                            "items": {"type": "string"},
                            "description": "Workspace-relative input files for image-to-image / image-to-video agents (e.g. [\"figures/src.png\"]). A cloud agent injects them into its request body via the template's image placeholders; a CLI agent reads them at these paths. Max 16."
                        },
                        "params": {
                            "type": "object",
                            "description": "Request-template variables for a cloud agent, e.g. {\"size\":\"2048x1152\",\"quality\":\"high\",\"duration\":5}. Each value replaces the matching {key} placeholder in the agent's body template; keys may use letters, digits, '-' and '_'."
                        }
                    },
                    "required": ["agent_id", "task_description"]
                }
            }
        });
        if config.background_tools {
            subagent_tool["function"]["parameters"]["properties"]["run_in_background"] = json!({
                "type": "boolean",
                "description": "Delegate in the background: return a task id immediately instead of waiting. The result is delivered automatically before your next request and the turn stays open until it arrives — for long work you can do something else meanwhile."
            });
        }
        tools_list.push(subagent_tool);
    }

    // ── Explicit sub-agent creation ─────────────────────────────────────────
    // Only while self-evolution mode is on: the main agent may create roster
    // entries itself (manual-pointer injection — see `manuals.rs` / the
    // recorded design note), with the sub-agent system switched on or off —
    // building the roster must not require running it. Never advertised to a
    // sub-agent: the sub-agent helper builds its list from `get_all_tools`.
    //
    // The switch, not the roster: `call_subagent` needs an existing agent, but
    // `agent_admin` is what creates the FIRST one. Gating it on a non-empty
    // roster made a fresh workspace (or one whose agents were all deleted)
    // un-bootstrappable, while the `create-subagent` manual was announced in
    // that very state — the model was pointed at a tool it could not call.
    if tools::agent_admin::is_available(config) {
        tools_list.push(tools::agent_admin::definition());
    }

    // `background_task` is announced only while something in the payload can
    // actually start one: the flag arrives from three paths (local tools, MCP
    // tools, sub-agent delegation), so the assembled list decides, not the
    // switch. A payload without a single `run_in_background` property would
    // otherwise advertise a control tool with nothing to control.
    tools::prune_unreachable_background_control(&mut tools_list);

    (
        tools_list,
        mcp_tool_map,
        (state.mcp_revision(), state.plugins.revision()),
    )
}

/// Render the session's embedded sub-agent roles (`+agent` in the composer) as
/// a system-prompt block.
///
/// The block is appended to the main system prompt: a role defines *how* the
/// assistant answers, while tools, the model and approval rules stay the main
/// agent's. Empty/blank prompts are skipped, and an empty list renders nothing
/// so the caller leaves the prompt byte-identical to a normal session.
pub(crate) fn render_embedded_roles(roles: &[db::EmbeddedRole]) -> String {
    let mut block = String::new();
    for role in roles {
        let prompt = role.prompt.trim();
        if prompt.is_empty() {
            continue;
        }
        if block.is_empty() {
            block.push_str(
                "EMBEDDED ROLES: the user attached the following specialist role(s) to this \
                 conversation with `+agent`. Adopt each role as your own operating persona and \
                 follow it alongside the instructions above. Safety, tool and approval rules win \
                 over a role; tool access, the model and permissions are unchanged by it. Do not \
                 delegate to an embedded role with `call_subagent` — you act as it directly.",
            );
        }
        let name = role.name.trim();
        let name = if name.is_empty() {
            role.id.as_str()
        } else {
            name
        };
        block.push_str(&format!("\n\n## Embedded role: {name}"));
        let description = role.description.trim();
        if !description.is_empty() {
            block.push('\n');
            block.push_str(description);
        }
        block.push('\n');
        block.push_str(prompt);
    }
    block
}

/// Identity of one round's prompt, kept in the log metadata.
///
/// `interaction_log.input_data` holds the whole prompt of the round but is
/// capped to `log_payload_max_kb`, so this is what survives the cut: how many
/// messages the round sent, their roles, the serialized size and an FNV-1a
/// fingerprint that recognises the same prompt across rounds without storing it
/// again.
fn prompt_digest(snapshot: &Value, body: &str) -> Value {
    let messages = snapshot
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut roles = serde_json::Map::new();
    for message in &messages {
        let role = message.get("role").and_then(Value::as_str).unwrap_or("?");
        let count = roles.get(role).and_then(Value::as_u64).unwrap_or(0);
        roles.insert(role.to_string(), json!(count + 1));
    }
    json!({
        "messages": messages.len(),
        "roles": Value::Object(roles),
        "chars": body.chars().count(),
        "fnv1a": crate::db::payload_fingerprint(body),
    })
}

/// Record one streamed request in the API monitor and the interaction log.
///
/// The two writes share the one connection every other command goes through,
/// so they run on a blocking thread rather than the async worker: a turn's own
/// bookkeeping used to be able to sit in a `busy_timeout` wait with a UI
/// command queued behind it, and the streaming loop paid that delay in
/// wall-clock time between two rounds. Nothing waits for the log to land.
fn log_request_round(
    app: &AppHandle,
    session_id: &str,
    active_model: &str,
    request_snapshot: Value,
    result: Result<StreamResult, String>,
    duration_ms: i64,
) {
    let app = app.clone();
    let session_id = session_id.to_string();
    let active_model = active_model.to_string();
    tauri::async_runtime::spawn_blocking(move || {
        // The app can be gone by the time this runs — a quit right after the
        // turn's last round must not turn a metric into a panic.
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        write_request_round(
            &state,
            &session_id,
            &active_model,
            &request_snapshot,
            &result,
            duration_ms,
        );
    });
}

/// Sessions whose last request shape is remembered for `prefix_break`.
const PROMPT_SHAPE_SESSIONS: usize = 32;
/// A round whose prefix matched but whose cache hit fell below this is worth a
/// WARN line (TTL expiry, provider-side eviction, or a break we could not name).
const PROMPT_CACHE_HIT_WARN_RATIO: f64 = 0.9;

/// Character floor for the per-round tail line: below this the append is a
/// couple of hundred tokens and printing it would bury the rounds that matter.
/// A break is always printed, because a break is always worth reading.
const PROMPT_TAIL_LOG_CHARS: usize = 8_000;

/// Character sizes of the messages a round appends, by role.
///
/// `prompt_tokens - cached_tokens` is the round's miss, and appended text is
/// where most of it comes from: measured over the whole database, 63% of every
/// uncached token arrived as an append, against 4% for every kind of whole
/// prefix break combined. Which role owns that text is what decides whether
/// anything can be done about it — a tool result can be budgeted, a model's own
/// file write cannot — so it is worth one line per round.
///
/// Returns `(blocks, assistant, tool, user, other)`.
fn tail_breakdown(tail: &[Value]) -> (usize, usize, usize, usize, usize) {
    let mut assistant = 0usize;
    let mut tool = 0usize;
    let mut user = 0usize;
    let mut other = 0usize;
    for message in tail {
        let mut chars = message
            .get("content")
            .map(|content| content_to_text(content).chars().count())
            .unwrap_or(0);
        // A `write` call carries the file inside `tool_calls`, not in the
        // content, and it is the largest single append a round can produce.
        if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
            chars += calls
                .iter()
                .map(|call| call.to_string().chars().count())
                .sum::<usize>();
        }
        match message.get("role").and_then(Value::as_str) {
            Some("assistant") => assistant += chars,
            Some("tool") => tool += chars,
            Some("user") => user += chars,
            _ => other += chars,
        }
    }
    (tail.len(), assistant, tool, user, other)
}

/// Round-wide character budget for tool output, shared by every call of one
/// parallel round. The per-result cap stays where it is (`tools::execute`);
/// what was missing is that four results at that cap append four times the
/// text. Measured on a real database: rounds whose previous assistant message
/// was tiny still appended 7.9k tokens on average, and that append text was
/// half of everything the provider had to prefill again.
const TOOL_ROUND_BUDGET_CHARS: usize = 16_000;
/// Floor for one call's share, so a crowded round still shows every result.
/// The floor wins over the budget: a result nobody can read is worse than an
/// extra kilobyte of context.
const TOOL_ROUND_MIN_CHARS: usize = 2_500;

/// Split a round's budget across its calls, evenly and in order.
///
/// Pure so the arithmetic is testable without a turn. Each share is at least
/// [`TOOL_ROUND_MIN_CHARS`], so the total can exceed the budget when a round
/// has many calls — the floor is the promise, the budget is the target.
pub(super) fn round_tool_shares(budget: usize, count: usize) -> Vec<usize> {
    let mut shares = Vec::with_capacity(count);
    let mut left = budget;
    let mut pending = count;
    for _ in 0..count {
        let share = (left / pending.max(1)).max(TOOL_ROUND_MIN_CHARS);
        pending = pending.saturating_sub(1);
        left = left.saturating_sub(share);
        shares.push(share);
    }
    shares
}

/// The blocking half of [`log_request_round`].
///
/// Metrics only: the full prompt is stored (capped) in
/// `interaction_log.input_data`, and writing a second copy doubled the database
/// size. Side effects are logging only — the loop state is untouched.
fn write_request_round(
    state: &AppState,
    session_id: &str,
    active_model: &str,
    request_snapshot: &Value,
    result: &Result<StreamResult, String>,
    duration_ms: i64,
) {
    // Injection accounting (Settings → Security). Taken from the body that was
    // actually sent: `request_body` is not persisted, so a later report could
    // never rebuild these numbers. Off leaves the three columns NULL, which
    // the report reads as "not recorded" rather than "nothing sent".
    let record_accounting = crate::util::lock_recover(&state.config).security.user_injection_check;
    // Encoding the prompt costs a few milliseconds, so it only runs when the
    // switch is on.
    let (user_chars, body_chars, prompt_estimate) = match record_accounting
        .then(|| crate::security::body_accounting(request_snapshot))
    {
        Some(accounting) => (
            Some(accounting.user_chars as i64),
            Some(accounting.body_chars as i64),
            Some(accounting.prompt_estimate as i64),
        ),
        None => (None, None, None),
    };
    // Where this round's prompt prefix first diverges from the previous round
    // of the same session — `None` is the pure-append (cache-hit) case. Only
    // block-level fingerprints are kept between rounds, so a 1 MB prompt costs
    // one pass of hashing and leaves nothing of itself in memory.
    let (prefix_break, tail) = {
        let shape = crate::llm_complete::prompt_shape(request_snapshot);
        let messages = request_snapshot
            .get("messages")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let mut shapes = crate::util::lock_recover(&state.prompt_shapes);
        let previous = shapes.get(session_id).cloned();
        if previous.is_none() && shapes.len() >= PROMPT_SHAPE_SESSIONS {
            shapes.clear();
        }
        shapes.insert(
            session_id.to_string(),
            (active_model.to_string(), shape.clone()),
        );
        match previous {
            Some((previous_model, previous_shape)) => {
                let brk = crate::llm_complete::first_prefix_break(
                    &previous_shape,
                    &previous_model,
                    &shape,
                    active_model,
                    messages,
                );
                // The blocks the previous request had are the ones this one
                // shares with it, so their count is where the append starts.
                // A `truncated@n` break starts lower; counting the shifted
                // region as new is right, because the provider re-prefilled it.
                let seen = previous_shape.blocks.len().min(messages.len());
                (brk, tail_breakdown(&messages[seen..]))
            }
            None => (Some("cold".to_string()), tail_breakdown(messages)),
        }
    };
    // One line per round that either broke the prefix or appended enough text
    // to matter (see `tail_breakdown`).
    if prefix_break.is_some() || tail.1 + tail.2 + tail.3 + tail.4 >= PROMPT_TAIL_LOG_CHARS {
        if let Ok(logger) = state.logger.lock() {
            logger.log(
                "INFO",
                &format!(
                    "prompt tail: session_id={session_id}, appended_blocks={}, \
                     chars(assistant={}, tool={}, user={}, other={}), prefix_break={:?}",
                    tail.0, tail.1, tail.2, tail.3, tail.4, prefix_break
                ),
            );
        }
    }
    match &result {
        Ok(sr) => {
            // Log successful request
            let tool_calls_json = if sr.tool_calls.is_empty() {
                String::new()
            } else {
                serde_json::to_string(
                    &sr.tool_calls
                        .iter()
                        .map(|(id, name, args)| {
                            json!({
                                "id": id, "name": name, "arguments": args
                            })
                        })
                        .collect::<Vec<_>>(),
                )
                .unwrap_or_default()
            };
            let db = crate::db::lock_db(&state);
            // `request_body` is deliberately not written: the full prompt is
            // already recorded once in `interaction_log.input_data`, and
            // storing a second copy doubled the database size
            // (~92 KiB per request). This table keeps the metrics.
            let api_row_error = db
                .execute(
                    "INSERT INTO api_requests (session_id, model, response_content, reasoning_content, tool_calls, finish_reason, prompt_tokens, completion_tokens, cached_tokens, reasoning_ms, first_token_ms, duration_ms, user_chars, body_chars, prompt_estimate, prefix_break) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                    rusqlite::params![
                        session_id,
                        active_model,
                        sr.content,
                        sr.reasoning_content,
                        tool_calls_json,
                        sr.finish_reason,
                        sr.prompt_tokens,
                        sr.completion_tokens,
                        sr.cached_tokens.map(i64::from),
                        sr.timing.reasoning_ms.map(i64::from),
                        sr.timing.first_token_ms.map(i64::from),
                        duration_ms,
                        user_chars,
                        body_chars,
                        prompt_estimate,
                        prefix_break.as_deref(),
                    ],
                )
                .err();
            // Log to interaction_log table
            let request_body_display = request_snapshot.to_string();
            let response_display = sr.content.clone();
            // Cache-hit metrics travel in the interaction metadata so the
            // Monitor detail view (and the list chip) can show them without
            // touching the interaction schema. The round's streamed phase
            // timings ride along so the detail pane can explain the wait.
            let usage_metadata = {
                let mut meta = serde_json::Map::new();
                // The prompt body is capped on the way into the log
                // (`db::save_interaction_log`), so the digest is what still
                // identifies this round once the middle of it was cut.
                meta.insert(
                    "prompt".into(),
                    prompt_digest(request_snapshot, &request_body_display),
                );
                if let Some(cached) = sr.cached_tokens {
                    meta.insert("prompt_tokens".into(), json!(sr.prompt_tokens));
                    meta.insert("cached_tokens".into(), json!(cached));
                    meta.insert(
                        "hit_ratio".into(),
                        json!(if sr.prompt_tokens > 0 {
                            ((cached as f64) / (sr.prompt_tokens as f64)).clamp(0.0, 1.0)
                        } else {
                            0.0
                        }),
                    );
                }
                // Where the prefix broke relative to the previous round of
                // this session: `null` for a pure append, otherwise `cold` /
                // `<kind>@<index>` / `tools` / `model` / `truncated@<n>`. A
                // row written before this column existed has no key at all.
                meta.insert("prefix_break".into(), json!(prefix_break));
                if let Some(ms) = sr.timing.reasoning_ms {
                    meta.insert("reasoning_ms".into(), json!(ms));
                }
                if let Some(ms) = sr.timing.first_token_ms {
                    meta.insert("first_token_ms".into(), json!(ms));
                }
                (!meta.is_empty()).then(|| Value::Object(meta).to_string())
            };
            log_interaction(
                &db,
                &session_id,
                "llm_api",
                &active_model,
                "chat_completion",
                request_body_display,
                response_display,
                None,
                duration_ms,
                usage_metadata,
            );
            drop(db);
            if let Some(err) = api_row_error {
                // This insert used to be `let _ =`: a database whose
                // `api_requests` table lacked a column kept every round out of
                // the Monitor without a word. `init_schema` verifies the
                // columns at open now, so what is left here is the honest
                // failure (disk full, lock) and it is worth a line.
                log_app_event(
                    state,
                    "WARN",
                    format!(
                        "api_requests row not stored: session_id={session_id}, error={err}"
                    ),
                );
            }
            log_app_event(
                state,
                "INFO",
                format!(
                    "chat_completion request succeeded: session_id={}, finish_reason={}, duration_ms={}",
                    session_id, sr.finish_reason, duration_ms
                ),
            );
            // A hit ratio below the warn line with a named break is the reading
            // the `prefix_break` column exists for: "the cache missed" becomes
            // "this block changed". `cold` is a session start, not a break.
            if let Some(cached) = sr.cached_tokens {
                if sr.prompt_tokens > 0 {
                    let hit_ratio = cached as f64 / sr.prompt_tokens as f64;
                    let kind = prefix_break.as_deref().unwrap_or("matched");
                    if hit_ratio < PROMPT_CACHE_HIT_WARN_RATIO && kind != "cold" {
                        log_app_event(
                            state,
                            "WARN",
                            format!(
                                "prompt cache break: session_id={session_id}, kind={kind}, hit_ratio={hit_ratio:.3}, cached_tokens={cached}/{}, model={active_model}",
                                sr.prompt_tokens
                            ),
                        );
                    }
                }
            }
        }
        Err(err) => {
            // Log failed request (metrics only — see the success branch for
            // why the prompt body is not duplicated here).
            let db = crate::db::lock_db(&state);
            let api_row_error = db
                .execute(
                    "INSERT INTO api_requests (session_id, model, finish_reason, duration_ms, error, user_chars, body_chars, prompt_estimate, prefix_break) \
                     VALUES (?1, ?2, 'error', ?3, ?4, ?5, ?6, ?7, ?8)",
                    rusqlite::params![
                        session_id,
                        active_model,
                        duration_ms,
                        err,
                        user_chars,
                        body_chars,
                        prompt_estimate,
                        prefix_break.as_deref(),
                    ],
                )
                .err();
            // Log to interaction_log table
            let request_body_display = request_snapshot.to_string();
            let prompt_metadata = json!({
                "prompt": prompt_digest(request_snapshot, &request_body_display),
                "prefix_break": prefix_break,
            })
            .to_string();
            log_interaction(
                &db,
                &session_id,
                "llm_error",
                &active_model,
                "chat_completion",
                request_body_display,
                String::new(),
                Some(err.clone()),
                duration_ms,
                Some(prompt_metadata),
            );
            drop(db);
            if let Some(err) = api_row_error {
                log_app_event(
                    state,
                    "WARN",
                    format!(
                        "api_requests failure row not stored: session_id={session_id}, error={err}"
                    ),
                );
            }
            log_app_event(
                state,
                "ERROR",
                format!(
                    "chat_completion request failed: session_id={}, duration_ms={}, {}, error={}",
                    session_id,
                    duration_ms,
                    content_parts_signature(&request_snapshot),
                    err
                ),
            );
        }
    }
}

/// Persist a substantive final answer before the turn closes, unless the model
/// already wrote memory through the `memory` tool. Control markers are
/// stripped first: they are signals, not answer text.
fn record_turn_conclusion(
    app: &AppHandle,
    state: &State<'_, AppState>,
    config: &crate::AppConfig,
    session_id: &str,
    final_answer: Option<String>,
    memory_tool_called: bool,
) {
    // Plan mode never writes — including the silent writers: the automatic
    // conclusion recorder stays off for a plan-mode turn.
    if config.plan_mode {
        return;
    }
    // ── Automatic conclusion recording ──────────────────────────────────────
    // If the turn ended with a substantive final answer that reads like a
    // conclusion, and the LLM did not already persist it via the `memory`
    // tool, record it so it survives across sessions. Self-evolution mode
    // routes it into the dedicated evolution area instead of `repo`.
    if let Some(answer) = final_answer {
        // Answer-level control markers (goal loop + WAIT_EVT) are signals, not
        // answer text — they must not leak into the memory entry the answer
        // produces.
        let answer = strip_control_markers(&answer);
        let memory_enabled = config.effective_tools().iter().any(|t| t == "memory");
        if memory_enabled
            && !memory_tool_called
            && should_record_conclusion(&answer)
            && looks_like_conclusion(&answer)
        {
            let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
            let scope = if config.self_evolution_mode {
                crate::tools::memory::EVOLUTION_SCOPE
            } else {
                "repo"
            };
            record_conclusion_to_memory(&state, &app, &workspace_dir, &session_id, scope, &answer);
        }
    }
}

/// How many items of the session's active todo list are still open
/// (`pending` + `in_progress`). Zero when there is no list or it cannot be
/// read — a missing list must never be reported as unfinished work.
fn unfinished_count(workspace_dir: &Path, session_id: &str) -> usize {
    todos::active_list_snapshot(workspace_dir, session_id)
        .ok()
        .flatten()
        .map(|list| (list.pending.max(0) + list.in_progress.max(0)) as usize)
        .unwrap_or(0)
}

/// The notice that ends the turn instead of a goal-loop nudge, when the
/// unfinished items are waiting on something the app or the user will bring.
///
/// `None` means "nudge": the model has given no reason to stop.
///
/// A pending timer suspends the loop only when the timer was armed **in this
/// turn**. `count_for_session` counts every timer of the session, including
/// one armed in an earlier turn (a 30-day watch, say); treating any of those
/// as "the model is waiting" suspended the goal loop on every later turn of
/// the session, with no nudge and no way for the user to see why.
///
/// An explicit trailing `[WAIT_EVT: …]` always suspends: the model says what
/// it waits for, whether or not a timer can deliver it.
fn goal_suspension(
    timer_armed_this_turn: bool,
    pending_timers: usize,
    wait_reason: Option<&str>,
) -> Option<String> {
    if timer_armed_this_turn && pending_timers > 0 {
        return Some(match wait_reason {
            Some(reason) => format!(
                "[System] Todo goal suspended: {pending_timers} timer(s) pending \
and WAIT_EVT ({reason}) — the turn resumes when a timer fires or the user replies."
            ),
            None => format!(
                "[System] Todo goal suspended: {pending_timers} timer(s) pending \
— the turn resumes when a timer fires."
            ),
        });
    }
    wait_reason.map(|reason| {
        format!(
            "[System] Todo goal suspended (WAIT_EVT): waiting for {reason}. \
The plan resumes on the next turn."
        )
    })
}

/// The backend nudge pushed when the model's final answer follows a tool round
/// that had a failed call, with no open todo plan to keep the turn going (the
/// goal loop covers the other case). `failed` is one `(tool, failure line)`
/// per failed step of that round.
///
/// Without it a turn with no todo list had nothing left to hold it open: one
/// timeout or one non-zero exit, and the conversation was "completed" over an
/// unfinished task with the failed step never mentioned. The nudge names the
/// failure and asks for one of the three honest moves — retry it properly,
/// take another route, or say what is blocking.
fn failed_round_nudge(failed: &[(String, String)]) -> String {
    let lines = failed
        .iter()
        .map(|(tool, summary)| {
            let summary = summary.trim();
            if summary.is_empty() {
                format!("- `{tool}` failed")
            } else {
                format!("- `{tool}`: {summary}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "{CONTEXT_FAILURE_MARKER}\nYour final answer would end the turn, but the tool round before it \
had a failed call:\n{lines}\n\nDo not leave that step unexplained: retry it with what the failure needs \
(a timeout — a larger timeout_seconds, an MCP call as \"run_in_background\": true; a wrong argument or \
path — fix it), take another route, or — if you are blocked on something only the user can provide — \
say exactly what it is and what you already tried. Then finish with your answer."
    )
}

/// A compression pass's request-only checkpoint note plus how many requests
/// still carry it (see `CONTEXT_COMPRESSION_CHECKPOINT_MARKER`). Kept beside
/// `CoverageState` rather than inside it: coverage is persisted bookkeeping,
/// this is a live reminder that never outlives the turn.
struct CompressionCheckpoint {
    note: String,
    requests_left: u8,
    /// Requests that actually carried the note so far (the log lines and the
    /// trace report it, so "obeyed after 1 request" stays distinguishable
    /// from "lapsed after 2").
    shown: u8,
    /// Index of this pass's `TraceCompression` entry (see
    /// `tools::memory::TurnTrace::note_compression`), so the outcome the
    /// engine already knows — shown / obeyed / lapsed — lands in the turn
    /// trace and the ratio can be measured instead of argued about.
    trace_index: usize,
}

/// The `tool:action` label of the first recall call in a response: a
/// `history_recall` call (any action), or a `memory` call whose scope reaches
/// the session scope (explicit `session` / `all`, or the default). An
/// unrelated repo or evolution memory call is not a review of the compressed
/// transcript and does not obey the checkpoint.
fn recall_call_label(tool_calls: &[(String, String, String)]) -> Option<String> {
    for (_, name, args) in tool_calls {
        let parsed = serde_json::from_str::<Value>(args).ok();
        let is_recall = if name == "history_recall" {
            true
        } else if name == "memory" {
            parsed
                .as_ref()
                .map(|args| {
                    matches!(
                        args["scope"].as_str(),
                        None | Some("session") | Some("all")
                    )
                })
                .unwrap_or(false)
        } else {
            false
        };
        if !is_recall {
            continue;
        }
        let action = parsed
            .as_ref()
            .and_then(|args| args["action"].as_str())
            .unwrap_or("");
        return Some(if action.is_empty() {
            name.clone()
        } else {
            format!("{name}:{action}")
        });
    }
    None
}

/// Persist a compression pass, charge its summary request to the turn and
/// advance the coverage bookkeeping. Also queues the checkpoint note for the
/// next requests — every compression path (predictive, reactive, post-response
/// and model switch) goes through here, so none of them can cut the prompt
/// without telling the model where the cut was and how to look behind it —
/// and records the pass in the turn trace (`TraceCompression`), where the
/// checkpoint's fate (`obeyed` / `lapsed`) is kept as the acceptance metric.
#[allow(clippy::too_many_arguments)]
fn apply_compression_outcome(
    state: &State<'_, AppState>,
    session_id: &str,
    turn: &crate::turn::LlmTurn,
    coverage: &mut CoverageState,
    outcome: &CompressionOutcome,
    checkpoint: &mut Option<CompressionCheckpoint>,
    trace: &mut TurnTraceGuard,
    trigger: &str,
) {
    persist_session_summary(state, session_id, outcome);
    // Archive the pass in the session memory scope as well. `session_summaries`
    // keeps ONE row per session — a later pass overwrites the earlier detail —
    // while this map keeps every pass, and `memory` `list`/`search` (scope
    // `session`) reads it. The summary message names the key prefix, so a
    // detail a deep pass dropped can be looked up instead of guessed.
    {
        let entry = crate::llm_complete::session_archive_entry(outcome);
        let key = entry
            .get("key")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
        let mut memories = crate::util::lock_recover(&state.session_memories);
        let session_mem = memories.entry(session_id.to_string()).or_default();
        session_mem.insert(key, entry);
        crate::tools::memory::persist_session_memory(&workspace_dir, session_id, session_mem);
    }
    // The summarizer streams with every UI event off, so its tokens never
    // reached the usage gauge. Report the provider's real figures here, or the
    // most expensive part of a compression stays invisible.
    if outcome.summary_usage.prompt_tokens > 0 || outcome.summary_usage.completion_tokens > 0 {
        turn.record_usage(
            outcome.summary_usage.prompt_tokens,
            outcome.summary_usage.completion_tokens,
            outcome.summary_usage.cached_tokens,
        );
    }
    coverage.offset = outcome.covered_messages;
    coverage.boundary = outcome.boundary_text.clone();
    let archive_key = session_archive_key(outcome.covered_messages);
    let trace_index = trace.note_compression(trigger, outcome.covered_messages, &archive_key);
    *checkpoint = Some(CompressionCheckpoint {
        note: render_compression_checkpoint(outcome),
        requests_left: CONTEXT_COMPRESSION_CHECKPOINT_REQUESTS,
        shown: 0,
        trace_index,
    });
}

/// Everything the tool round needs, bundled so the round reads as one unit
/// instead of a 260-line stretch inside the request loop.
/// Holds one turn's structured trace and writes it on the way out — on the
/// answer path, on an upstream error and on Stop alike.
///
/// A guard rather than a call at the end of the turn: `run_chat_turn` has many
/// exits, and the failing ones are exactly the turns a maintenance pass wants
/// to read. `Drop` is the safety net; the answer path calls [`Self::finish`]
/// first so a completed turn is not filed as `incomplete`.
struct TurnTraceGuard {
    workspace_dir: std::path::PathBuf,
    trace: crate::tools::memory::TurnTrace,
    enabled: bool,
    written: bool,
}

impl TurnTraceGuard {
    fn new(
        workspace_dir: std::path::PathBuf,
        trace: crate::tools::memory::TurnTrace,
        enabled: bool,
    ) -> Self {
        Self {
            workspace_dir,
            trace,
            enabled,
            written: false,
        }
    }

    fn finish(&mut self, outcome: &str) {
        if !self.enabled || self.written {
            return;
        }
        self.trace.outcome = outcome.to_string();
        // A checkpoint still pending here never got its answer: file it as
        // `unresolved`, not `pending`, so the trace stats count it.
        self.trace.seal_compression_checkpoints();
        self.written = true;
        // Best-effort: a trace that cannot be written must never fail a turn.
        let _ = crate::tools::memory::write_turn_trace(&self.workspace_dir, &self.trace);
    }
}

impl std::ops::Deref for TurnTraceGuard {
    type Target = crate::tools::memory::TurnTrace;
    fn deref(&self) -> &Self::Target {
        &self.trace
    }
}

impl std::ops::DerefMut for TurnTraceGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.trace
    }
}

impl Drop for TurnTraceGuard {
    fn drop(&mut self) {
        // A path that never reached `finish` (an early return, a cancelled
        // turn) still leaves its evidence: "incomplete" is itself a diagnosis.
        self.finish("incomplete");
    }
}

struct ToolRound<'a> {
    app: &'a AppHandle,
    state: &'a AppState,
    config: &'a crate::AppConfig,
    session_id: &'a str,
    skill_evolution_root: Option<&'a Path>,
    subagents_enabled: bool,
    mcp_tool_map: &'a std::collections::HashMap<String, (mcp::McpServer, String)>,
    enabled_agents: &'a [agents::SubAgent],
    turn_cancelled: &'a Arc<AtomicBool>,
    activated_skills: &'a [String],
    workspace_dir_for_roots: &'a Path,
    loaded_this_turn: &'a mut std::collections::HashSet<String>,
    active_skill_dirs: &'a mut Vec<(String, PathBuf)>,
    turn: &'a crate::turn::LlmTurn,
    guard: &'a turn_guard::ToolFailureGuard,
    failure_limit: u32,
    memory_tool_called: &'a mut bool,
    budget_stop: &'a mut Option<turn_guard::BudgetStop>,
    /// Set by the round when a `timer_set` call succeeded; the goal loop
    /// reads it to tell "armed in this turn" from "left over from an earlier
    /// turn" (see `goal_suspension`).
    timer_armed: &'a mut bool,
    /// The turn's structured trace: every step this round executes is recorded
    /// here (`tools::memory::trace`).
    trace: &'a mut crate::tools::memory::TurnTrace,
}

/// Await one tool call and report how long it took.
///
/// A free function rather than a block inside the dispatch loop: the calls
/// borrow the turn's `&mut` accumulators, so each future has to borrow on
/// creation (`FnMut`, one at a time) instead of moving the reference into an
/// `async move`. Timing here — rather than around `join_all` — is what keeps a
/// concurrent segment from charging every call for the slowest sibling.
async fn timed<F>(future: F) -> (crate::tools::ToolResult, u64)
where
    F: std::future::Future<Output = crate::tools::ToolResult>,
{
    let started = std::time::Instant::now();
    let result = future.await;
    (result, started.elapsed().as_millis() as u64)
}

/// Plan and execute one tool-call round, then settle its results in
/// `tool_calls` order. Blocked calls (disabled tool / spent budget) are
/// answered with their notice, so every `tool_call_id` still gets one `tool`
/// message; results are written back by index to keep the model's order.
async fn run_tool_round(round: ToolRound<'_>, sr: &StreamResult, all_messages: &mut Vec<Value>) {
    let ToolRound {
        app,
        state,
        config,
        session_id,
        skill_evolution_root,
        subagents_enabled,
        mcp_tool_map,
        enabled_agents,
        turn_cancelled,
        activated_skills,
        workspace_dir_for_roots,
        loaded_this_turn,
        active_skill_dirs,
        turn,
        guard,
        failure_limit,
        memory_tool_called,
        budget_stop,
        timer_armed,
        trace,
    } = round;
    let mut pending_skill_context_messages: Vec<Value> = vec![];
    struct PlannedCall {
        id: String,
        name: String,
        args: String,
        parsed: Value,
        /// `Some(notice)` when the call must not run; the notice is the
        /// call's tool result.
        blocked: Option<String>,
        /// Classification only, so a blocked call never splits a segment
        /// it would not have run in anyway.
        concurrent: bool,
        /// Single-line `tool · arguments` label. Emitted as the round starts so
        /// the row shows its parameters even when the tool reports no progress
        /// of its own, and reused as the snapshot row's description.
        label: String,
        /// `file_actions`' action (`read`, `patch`, …). The row's kind glyph
        /// comes from `(name, action)`: the same tool is a read or a write
        /// depending on it, and those two carry different hues.
        action: Option<String>,
        /// Whether this call opened a transcript row of its own. A
        /// background-routed call and a sub-agent own a different row, so
        /// neither may be touched by a `tool-call` line — including `start`.
        has_row: bool,
    }

    let mut planned: Vec<PlannedCall> = Vec::with_capacity(sr.tool_calls.len());
    for (id, name, args) in &sr.tool_calls {
        if name == "memory" {
            *memory_tool_called = true;
        }
        let parsed: Value = serde_json::from_str(args).unwrap_or_default();
        let is_mcp = mcp_tool_map.contains_key(name.as_str());

        // The failure limit governs MCP tools only: a built-in tool that fails
        // is the *call's* fault (a wrong path, a bad argument, shell syntax)
        // and retrying with better arguments is the recovery the loop is built
        // for — disabling `run_shell` or `file_actions` for the rest of the
        // session would strand the turn instead. An MCP tool fails from outside
        // the process (dead server, schema drift), where no retry can help.
        // See `turn_guard`.
        let gate = if is_mcp {
            guard.blocked_notice(&session_id, name, failure_limit)
        } else {
            None
        };
        let blocked = match gate {
            Some(notice) => Some(notice),
            None => match turn.record_tool_call() {
                Some(stop) => {
                    *budget_stop = Some(stop);
                    Some(turn_guard::budget_notice(name))
                }
                None => None,
            },
        };
        let label = tools::outcome::call_label(name, &parsed);
        // The row's kind glyph is chosen from this pair before the call runs.
        let action = parsed.get("action").and_then(Value::as_str).map(str::to_string);
        let mut has_row = false;
        if let Some(notice) = &blocked {
            let reason = turn_guard::blocked_reason_code(notice);
            // One event creates and settles the row: a blocked call never
            // reports progress, and an open row left behind would sit there
            // until the answer starts streaming. It is not a failure — the tool
            // never got the chance to fail.
            tools::emit_tool_call_blocked(
                &app,
                &session_id,
                id.as_str(),
                name,
                action.as_deref(),
                &label,
                reason,
            );
            log_app_event(
                state,
                "WARN",
                format!(
                    "tool call not executed: session_id={}, tool={}, reason={}",
                    session_id, name, reason
                ),
            );
        } else {
            // A runnable call opens its row now, arguments included: a tool that
            // reports no progress of its own (`memory`, `todos`, `calculator`)
            // would otherwise appear only once it finished, as a bare name, and
            // a parallel round could not be followed at all. A tool with a line
            // of its own overwrites this one a moment later.
            //
            // Two kinds of call are skipped: a background-routed call owns the
            // background panel's row, and a sub-agent owns its task row — their
            // settlement never comes through `tool-call`, so a row opened here
            // would sit "queued" for the rest of the turn.
            let backgrounded = config.background_tools
                && background_requested(&parsed)
                && name != "call_subagent";
            if !backgrounded && name != "call_subagent" {
                tools::emit_tool_call_open(
                    &app,
                    &session_id,
                    id.as_str(),
                    name,
                    action.as_deref(),
                    &label,
                );
                has_row = true;
            }
        }

        let concurrent = matches!(
            tools::batch::call_mode(name, &parsed, is_mcp),
            tools::batch::CallMode::Concurrent
        );
        planned.push(PlannedCall {
            id: id.clone(),
            name: name.clone(),
            args: args.clone(),
            parsed,
            blocked,
            concurrent,
            label,
            action,
            has_row,
        });
    }

    // ── Execute ──────────────────────────────────────────────────────────
    // Neighbouring concurrent calls share one segment and run at the same
    // time (`max_parallel_tools`, default 4). A barrier — `use_skill`, a
    // mutating `file_actions`, `memory`, `todos`, a timer, mission state —
    // is a one-element segment and therefore runs alone, in order, exactly
    // like the whole round did before batching. Results are written back
    // by index, so the `tool` messages below keep the order the model
    // emitted whatever order the calls finished in.
    let mut results: Vec<Option<crate::tools::ToolResult>> = vec![None; planned.len()];
    // Per-call time. A concurrent segment would otherwise charge every call for
    // the slowest sibling, and the row would report a duration the tool never
    // took.
    let mut elapsed_ms: Vec<u64> = vec![0; planned.len()];
    // What each call produced, measured the moment it finished. The settle
    // pass reads it for the snapshot row instead of measuring the same text a
    // second time.
    let mut outcomes: Vec<Option<tools::outcome::ToolOutcome>> = vec![None; planned.len()];
    let max_parallel = if config.parallel_tools {
        config
            .max_parallel_tools
            .clamp(1, crate::MAX_PARALLEL_TOOLS) as usize
    } else {
        1
    };
    // A blocked call never runs, so it must not split a concurrent segment
    // either: only the calls that will really run take part in the plan, and
    // `live` maps a plan position back to its `tool_calls` index.
    let live: Vec<usize> = (0..planned.len())
        .filter(|&index| planned[index].blocked.is_none())
        .collect();
    let modes: Vec<tools::batch::CallMode> = live
        .iter()
        .map(|&index| {
            if planned[index].concurrent {
                tools::batch::CallMode::Concurrent
            } else {
                tools::batch::CallMode::Barrier
            }
        })
        .collect();
    let segments = tools::batch::plan_segments(&modes);
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();

    // Measure one call that ran and settle its row.
    //
    // The outcome is measured before anything appends to the result (the
    // budget and disabled-tool notices are prose about the turn, not the
    // tool's output, and must not become the row's error line). The row is
    // closed here, when the call finishes, rather than in the settle pass:
    // with several calls in flight a fast sibling used to keep its "running"
    // row until the slowest call of the whole round returned.
    let settle_row = |call: &PlannedCall,
                      result: &crate::tools::ToolResult,
                      elapsed: u64,
                      cancelled: bool|
     -> tools::outcome::ToolOutcome {
        let outcome = tools::outcome::measure(&call.name, &call.parsed, result, elapsed);
        // A sub-agent owns its own task row (`agent-task-*`) and a
        // background-routed call owns the `background-task-state` row: neither
        // may gain a settled "tool" twin. `has_row` is false for both (and for
        // a blocked call, which never ran).
        if call.has_row {
            let failed = result.counts_as_failure(cancelled);
            tools::emit_tool_call_done(
                &app,
                Some(&session_id),
                &call.id,
                &call.name,
                call.action.as_deref(),
                !failed,
                &outcome,
            );
        }
        outcome
    };

    for segment in segments {
        if turn_cancelled.load(Ordering::SeqCst) {
            break;
        }
        let runnable: Vec<usize> = segment.clone().map(|position| live[position]).collect();
        if runnable.is_empty() {
            continue;
        }

        // One call at a time: a barrier, a single-call segment, or a user
        // who set the concurrency to 1 (fully sequential).
        if runnable.len() == 1 || max_parallel == 1 {
            for &index in &runnable {
                // Stop is honoured between calls, not only between segments.
                // With the concurrency at 1 (or `parallel_tools` off) a round is
                // one segment however many calls the model emitted, so without
                // this a user who pressed Stop still waits for the whole queue —
                // ten `run_shell` calls, minutes of work nobody wants any more.
                // A call that never starts keeps `None` in `results`, and a
                // cancelled turn sends no further request (the loop breaks at
                // the top), so nothing is left half-answered: the window has
                // already settled its rows as `cancelled`/`skipped`.
                if turn_cancelled.load(Ordering::SeqCst) {
                    break;
                }
                let call = &planned[index];
                // Queued → running at the moment the call really begins: a
                // barrier that sat behind its concurrent siblings stops saying
                // "queued" when it becomes its turn, and the row's timer
                // starts from here.
                if call.has_row {
                    tools::emit_tool_call_start(
                        &app,
                        &session_id,
                        call.id.as_str(),
                        &call.name,
                        call.action.as_deref(),
                        &call.label,
                    );
                }
                let started = std::time::Instant::now();
                let result = if call.name == "use_skill" {
                    let (text, context) = load_skill_for_call(
                        &app,
                        &session_id,
                        &workspace_dir_for_roots,
                        &call.id,
                        &call.parsed,
                        &activated_skills,
                        &mut *loaded_this_turn,
                        &mut *active_skill_dirs,
                    );
                    if let Some(context) = context {
                        pending_skill_context_messages.push(context);
                    }
                    crate::tools::ToolResult::report(text)
                } else {
                    run_tool_call(
                        &app,
                        state,
                        &config,
                        &session_id,
                        &workspace_dir,
                        ToolCall {
                            id: &call.id,
                            name: &call.name,
                            args: &call.args,
                            parsed: &call.parsed,
                        },
                        skill_evolution_root.as_deref(),
                        &active_skill_dirs,
                        &mcp_tool_map,
                        &enabled_agents,
                        subagents_enabled,
                        &turn_cancelled,
                        turn,
                    )
                    .await
                };
                let elapsed = started.elapsed().as_millis() as u64;
                elapsed_ms[index] = elapsed;
                outcomes[index] = Some(settle_row(
                    call,
                    &result,
                    elapsed,
                    turn_cancelled.load(Ordering::SeqCst),
                ));
                results[index] = Some(result);
            }
            continue;
        }

        // Concurrent: a slot that frees starts the next call at once (batching
        // made everything behind a slow call wait for it), Stop is read at the
        // moment a call would start, and each row turns "running" → settled
        // when its own call does, not when the slowest sibling returns.
        let finished = tools::batch::run_round(&runnable, max_parallel, &turn_cancelled, |index| {
            let call = &planned[index];
            // Reborrow the two captures that are not `Copy`: the closure is
            // `Fn` (one call per tool call), so nothing may be moved out of it.
            let workspace_dir = &workspace_dir;
            let active_skill_dirs: &[(String, PathBuf)] = active_skill_dirs;
            Box::pin(async move {
                if call.has_row {
                    tools::emit_tool_call_start(
                        &app,
                        &session_id,
                        call.id.as_str(),
                        &call.name,
                        call.action.as_deref(),
                        &call.label,
                    );
                }
                let (result, elapsed) = timed(run_tool_call(
                    &app,
                    state,
                    &config,
                    &session_id,
                    workspace_dir,
                    ToolCall {
                        id: &call.id,
                        name: &call.name,
                        args: &call.args,
                        parsed: &call.parsed,
                    },
                    skill_evolution_root.as_deref(),
                    active_skill_dirs,
                    &mcp_tool_map,
                    &enabled_agents,
                    subagents_enabled,
                    &turn_cancelled,
                    turn,
                ))
                .await;
                let outcome = settle_row(
                    call,
                    &result,
                    elapsed,
                    turn_cancelled.load(Ordering::SeqCst),
                );
                (result, elapsed, outcome)
            })
        })
        .await;
        for (index, (result, elapsed, outcome)) in finished {
            results[index] = Some(result);
            elapsed_ms[index] = elapsed;
            outcomes[index] = Some(outcome);
        }
    }

    // ── One output budget per round ─────────────────────────────────────
    // Every result of the round is known here, before any of them becomes a
    // `tool` message, so the shares are decided in one place. A single-call
    // round is left alone: its per-result cap is already the right size.
    let in_round = results.iter().filter(|slot| slot.is_some()).count();
    if in_round > 1 {
        let shares = round_tool_shares(TOOL_ROUND_BUDGET_CHARS, in_round);
        let mut next = 0usize;
        for slot in results.iter_mut() {
            if let Some(result) = slot.as_mut() {
                if let Some(share) = shares.get(next) {
                    result.clip_to(*share);
                }
                next += 1;
            }
        }
    }

    // ── Settle ───────────────────────────────────────────────────────────
    // Failure accounting stays in `tool_calls` order and runs after the
    // whole round finished, so the guard's verdict never depends on which
    // of two concurrent calls happened to be polled first.
    for (index, call) in planned.iter().enumerate() {
        // A blocked call never ran: its notice *is* the result. A call with
        // neither means the turn was cancelled before it ran — nothing is
        // sent any more (the loop breaks at the top), and a fabricated
        // `tool` message would claim work that never happened.
        let Some(mut result) = results[index]
            .take()
            .or_else(|| call.blocked.clone().map(crate::tools::ToolResult::report))
        else {
            break;
        };

        // Measured when the call finished; a blocked call never ran, so its
        // notice is measured here. Either way it is taken before anything below
        // appends to `result`: the failure notice is prose about the turn's
        // budget, not the tool's output, and must not become the row's error
        // line.
        let outcome = outcomes[index].take().unwrap_or_else(|| {
            tools::outcome::measure(&call.name, &call.parsed, &result, elapsed_ms[index])
        });

        let mut settled_ok = call.blocked.is_none();
        // A sub-agent owns its own task row (`agent-task-*`); a generic
        // tool row next to it would be a second, empty step. A
        // background-routed call owns one too — the `background-task-state`
        // row — so it must not gain a settled "tool" twin.
        let backgrounded = config.background_tools
            && background_requested(&call.parsed)
            && call.name != "call_subagent";
        if call.blocked.is_none() {
            // A cancelled turn's tool results read like failures
            // ("cancelled by the user"), but the tool did nothing wrong:
            // see `ToolResult::counts_as_failure`.
            let failed = result.counts_as_failure(turn_cancelled.load(Ordering::SeqCst));
            settled_ok = !failed;
            // One line per executed step in the turn's trace: the failure
            // line for a failed call, the last line of the output otherwise.
            // A background-routed call has not run yet, so it is not a step.
            if !backgrounded {
                trace.note_step(
                    &call.name,
                    settled_ok,
                    outcome
                        .error
                        .as_deref()
                        .or(outcome.last_line.as_deref()),
                );
            }
            // A timer that was armed (not refused, not failed) is what makes
            // the session's pending timers a reason to suspend the goal loop.
            if call.name == "timer_set" && settled_ok {
                *timer_armed = true;
            }
            // Only MCP tools reach the breaker (see `turn_guard`). A
            // background-routed call has not run yet either: its placeholder is
            // not a success, so it must not reset a counter.
            let trip = if !backgrounded && mcp_tool_map.contains_key(call.name.as_str()) {
                guard.record(&session_id, &call.name, failed, failure_limit)
            } else {
                None
            };
            if let Some(trip) = trip {
                result.push_str("\n\n");
                result.push_str(&turn_guard::disabled_notice(
                    &call.name,
                    trip.failures,
                    failure_limit,
                    true,
                ));
                log_app_event(
                        state,
                        "WARN",
                        format!(
                            "tool disabled for this session: session_id={}, tool={}, failures={}, limit={}",
                            session_id, call.name, trip.failures, failure_limit
                        ),
                    );
                crate::events::emit(
                    &app,
                    crate::events::CHAT_NOTICE,
                    crate::events::ChatNotice::ToolDisabled {
                        session_id: session_id.to_string(),
                        tool: call.name.clone(),
                        failures: trip.failures,
                        limit: failure_limit,
                    },
                );
            }
            // The row was settled when the call finished (see `settle_row`),
            // not here: a fast call of a parallel round no longer keeps its
            // "running" row until the slowest sibling of the round returns.
            // Failure accounting above stays in `tool_calls` order.
        }

        // Live snapshot row for a webview re-attaching to this turn (see
        // `crate::turn`). Mirrors the rows the transcript settles from
        // `tool-call` events; sub-agent / background calls own their own rows
        // and are skipped here for the same reason as above.
        if !backgrounded && call.name != "call_subagent" {
            let blocked_reason = call.blocked.as_deref().map(turn_guard::blocked_reason_code);
            let mut row = json!({
                "task_id": &call.id,
                "agent_name": &call.name,
                "kind": "tool",
                "tool": &call.name,
                "description": &call.label,
                // A refused call is `blocked`, not a failure: the turn's
                // failure count never included it either.
                "status": if blocked_reason.is_some() {
                    "blocked"
                } else if settled_ok {
                    "done"
                } else {
                    "error"
                },
                "outcome": &outcome,
            });
            // The row shows one line of the result, not its first 400
            // characters: what the call printed last is the line a reader
            // needs, and the head is in `outcome.preview` behind the expander.
            if let Some(last) = &outcome.last_line {
                row["summary"] = json!(last);
            }
            if let Some(action) = &call.action {
                row["action"] = json!(action);
            }
            if let Some(reason) = blocked_reason {
                row["blocked"] = json!(true);
                row["blocked_reason"] = json!(reason);
            }
            if let Some(error) = &outcome.error {
                row["error"] = json!(error);
            }
            turn.record_tool_row(row);
        }

        all_messages.push(json!({
            "role": "tool",
            "tool_call_id": &call.id,
            "content": result.text,
        }));
    }

    all_messages.extend(pending_skill_context_messages);
}

/// Drop one tool-call round — its assistant message plus the tool responses
/// that follow it — from the request history, for the pairing-error retry.
///
/// `focus` is the `message[N]` index the provider reported, when it reports
/// one: the round containing that index goes. Without a usable index (or when
/// it names no round) the LAST round goes — the newest block is the one the
/// failed request added, so it is the most likely offender. Messages after the
/// dropped block (mid-turn injections delivered at the same boundary) are
/// kept. Returns whether anything was dropped.
pub(crate) fn drop_tool_round(messages: &mut Vec<Value>, focus: Option<usize>) -> bool {
    let is_round_assistant = |msg: &Value| {
        msg.get("role").and_then(|v| v.as_str()) == Some("assistant")
            && msg
                .get("tool_calls")
                .and_then(|v| v.as_array())
                .map(|tcs| !tcs.is_empty())
                .unwrap_or(false)
    };
    let block_end = |messages: &[Value], assistant_idx: usize| -> usize {
        let mut j = assistant_idx + 1;
        while j < messages.len()
            && messages[j].get("role").and_then(|v| v.as_str()) == Some("tool")
        {
            j += 1;
        }
        j
    };
    let last_round = |messages: &[Value]| -> Option<usize> {
        (0..messages.len())
            .rev()
            .find(|&i| is_round_assistant(&messages[i]))
    };

    let Some(mut assistant_idx) = last_round(messages) else {
        return false;
    };
    if let Some(n) = focus {
        if n < messages.len() {
            // The newest round assistant at or before the reported index —
            // only its own block may claim the index.
            if let Some(a) = (0..=n).rev().find(|&i| is_round_assistant(&messages[i])) {
                if n < block_end(messages, a) {
                    assistant_idx = a;
                }
            }
        }
    }
    let end = block_end(messages, assistant_idx);
    messages.drain(assistant_idx..end);
    true
}

/// The whole chat turn, running on the [`crate::turn::LlmTurn`] base:
/// orchestration, the main-agent tool loop, and the final answer. Extracted
/// from `chat_completion` so the command wrapper can run turn-end cleanup on
/// every exit path (final answer, upstream error, or Stop pressed) while
/// holding the shared sleep lock.
/// Deliver the output of background tool calls at a request boundary.
///
/// A background tool call returned a placeholder immediately (the protocol has
/// no slot for a late `tool` message). Its real output is delivered here, at a
/// request boundary, as a `user` message — and announced with `chat-injected`
/// so the UI stores it on the assistant row and replays it in later turns
/// exactly like a mid-turn injection.
fn deliver_background_results(
    app: &AppHandle,
    state: &AppState,
    turn: &crate::turn::LlmTurn,
    session_id: &str,
    all_messages: &mut Vec<Value>,
) {
    let background_results = state.background_tasks.take_deliverable(session_id);
    if background_results.is_empty() {
        return;
    }
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0);
    let mut items = Vec::with_capacity(background_results.len());
    for delivery in &background_results {
        let text = format_background_delivery(delivery);
        all_messages.push(json!({
            "role": "user",
            "content": text.clone(),
        }));
        items.push(crate::events::ChatInjectedItem {
            id: delivery.id.clone(),
            text,
            created_at_ms: now_ms,
            kind: Some("background_result".to_string()),
        });
    }
    log_app_event(
        state,
        "INFO",
        format!(
            "background results delivered: session_id={}, count={}",
            session_id,
            background_results.len()
        ),
    );
    for item in &items {
        turn.record_injection(json!({
            "id": item.id,
            "text": item.text,
            "created_at_ms": item.created_at_ms,
            "kind": item.kind,
        }));
    }
    crate::events::emit(
        &app,
        crate::events::CHAT_INJECTED,
        crate::events::ChatInjected {
            session_id: session_id.to_string(),
            items,
        },
    );
}

/// Whether an inbox item is another conversation's note rather than the user
/// speaking (`tools::session_activity`'s `send`).
fn is_peer_message(item: &crate::turn::TurnInboxItem) -> bool {
    item.kind.as_deref() == Some(crate::tools::session_activity::PEER_MESSAGE_KIND)
}

/// Deliver the user's mid-turn messages at a request boundary.
///
/// The user can append new information while the assistant is working (external
/// state changed, a wrong path, a new constraint). A request boundary is the
/// only safe place: an `assistant` message carrying `tool_calls` must stay
/// adjacent to its `tool` results, so the injected text goes AFTER the whole
/// round, right before the next request.
///
/// A turn whose last request was the final answer never reaches another
/// boundary — those items stay in the inbox, the window closes with the turn,
/// and the UI sends the text as a normal next-turn message.
fn deliver_injections(
    app: &AppHandle,
    state: &AppState,
    turn: &crate::turn::LlmTurn,
    session_id: &str,
    all_messages: &mut Vec<Value>,
) {
    let injections = turn.drain_injections();
    if injections.is_empty() {
        return;
    }
    for item in &injections {
        // A peer session message already carries its own coordination prefix
        // (`PEER_MESSAGE_PREFIX`): another conversation is speaking, not the
        // user changing the instruction, so the user-update wrapper — which
        // says "treat this as a new user message" — would say the opposite.
        let content = if is_peer_message(item) {
            item.text.clone()
        } else {
            format!("{}\n\n{}", MID_TURN_INJECTION_PREFIX, item.text)
        };
        all_messages.push(json!({
            "role": "user",
            "content": content,
        }));
    }
    log_app_event(
        state,
        "INFO",
        format!(
            "mid-turn injection delivered: session_id={}, count={}",
            session_id,
            injections.len()
        ),
    );
    // Only now is the text actually part of a request. The UI keeps showing an
    // item as "queued" until this event lands, so anything that never reached a
    // request is re-sent as a normal turn instead of vanishing.
    //
    // `session_id` lets the UI route the event: a turn that outlives the
    // conversation it started in (a foreground tool still running after Stop, a
    // confirmation timeout) must not announce its deliveries inside another
    // chat.
    crate::events::emit(
        &app,
        crate::events::CHAT_INJECTED,
        crate::events::ChatInjected {
            session_id: session_id.to_string(),
            items: injections
                .iter()
                .map(|item| crate::events::ChatInjectedItem {
                    id: item.id.clone(),
                    text: item.text.clone(),
                    created_at_ms: item.created_at_ms,
                    kind: item.kind.clone(),
                })
                .collect(),
        },
    );
    // The live snapshot keeps the same deliveries: a re-attaching webview
    // stores them on the assistant row when the turn settles.
    for item in &injections {
        let mut row = json!({
            "id": item.id,
            "text": item.text,
            "created_at_ms": item.created_at_ms,
        });
        if let Some(kind) = &item.kind {
            row["kind"] = json!(kind);
        }
        turn.record_injection(row);
    }
}

/// Tell the user and the model that this turn's budget is spent.
///
/// The turn does not die mid-flight: the next request goes out with
/// `tool_choice: "none"`, so the model answers from what it already collected.
fn announce_budget_stop(
    app: &AppHandle,
    state: &AppState,
    turn: &crate::turn::LlmTurn,
    session_id: &str,
    stop: turn_guard::BudgetStop,
    all_messages: &mut Vec<Value>,
) {
    let (rounds, tool_calls) = turn.budget_snapshot();
    let reason = if stop == turn_guard::BudgetStop::ToolCalls {
        "the tool-call limit was reached"
    } else {
        "the round limit was reached"
    };
    log_app_event(
        state,
        "WARN",
        format!(
            "turn budget exhausted: session_id={}, reason={}, rounds={}, tool_calls={}",
            session_id,
            stop.as_str(),
            rounds,
            tool_calls
        ),
    );
    crate::events::emit(
        &app,
        crate::events::CHAT_NOTICE,
        crate::events::ChatNotice::BudgetExhausted {
            session_id: session_id.to_string(),
            reason: stop.as_str().to_string(),
            rounds,
            tool_calls,
        },
    );
    // Appended at the tail as a `user` message: the prompt prefix stays
    // byte-identical (only new tokens are uncached), and no strict chat template
    // has to accept a `system` turn appearing after `tool` results.
    all_messages.push(json!({
        "role": "user",
        "content": format!(
            "{CONTEXT_BUDGET_MARKER}\nThe tool budget for this turn is spent \
({rounds} request(s), {tool_calls} tool call(s); {reason}). Do not call any tool. Answer now with \
the best final answer you can give from the material already collected, and state plainly what is \
still missing."
        ),
    }));
}

/// How many open plan items the stop-summary instruction names. Eight covers a
/// normal plan; a longer one is truncated because the instruction rides in the
/// prompt while the model can see the whole list in its own tool results.
const STOP_SUMMARY_MAX_ITEMS: usize = 8;

/// Why the coming request is the turn's last one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WrapUpCause {
    /// A turn guard limit (rounds / tool calls) is spent.
    Budget,
    /// The user pressed Stop and chose "summarize, then stop".
    StopRequest,
}

/// Decide whether this request boundary starts a wrap-up, and why.
///
/// `None` = the turn keeps going. A spent budget outranks a stop request: a turn
/// over its limit cannot run another tool round anyway, and the instruction that
/// goes out has to say what really ends the turn.
fn decide_wrap_up(
    budget_stop: Option<turn_guard::BudgetStop>,
    stop_requested: bool,
) -> Option<WrapUpCause> {
    if budget_stop.is_some() {
        Some(WrapUpCause::Budget)
    } else if stop_requested {
        Some(WrapUpCause::StopRequest)
    } else {
        None
    }
}

/// The answer a wrap-up falls back to when the model wrote nothing usable, so
/// neither ending is silent.
fn wrap_up_fallback(cause: Option<WrapUpCause>) -> &'static str {
    match cause {
        Some(WrapUpCause::StopRequest) => STOP_FALLBACK_ANSWER,
        _ => BUDGET_FALLBACK_ANSWER,
    }
}

/// Tell the user and the model that the turn is stopping because the *user*
/// asked, and turn the next request into the progress summary.
///
/// Shaped like [`announce_budget_stop`] — a `user` message at the tail, so the
/// prompt prefix stays byte-identical and no strict chat template has to accept
/// a `system` turn appearing after `tool` results — but the instruction is the
/// opposite of "give me your best final answer": the user wants to know where
/// the work stands (plan / done / not done), and how a later turn picks it up.
///
/// The caller switches tools off for that request (`wrap_up` →
/// `tool_choice: "none"`), so "do not call a tool" is enforced, not requested.
fn announce_stop_summary(
    app: &AppHandle,
    state: &AppState,
    turn: &crate::turn::LlmTurn,
    session_id: &str,
    all_messages: &mut Vec<Value>,
) {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let open_items = todos::unresolved_titles(&workspace_dir, session_id, STOP_SUMMARY_MAX_ITEMS);
    log_app_event(
        state,
        "INFO",
        format!(
            "stop requested with summary: session_id={session_id}, open_items={}",
            open_items.len()
        ),
    );
    // The reply that follows is a summary, not an answer to what the user asked
    // before pressing Stop. The transcript has to say why, or the next reader
    // takes a progress report for the answer.
    turn.emit_token(
        "\n\n[System] Stop requested: summarizing progress (plan / done / not done) and ending the turn.\n\n"
            .to_string(),
    );
    crate::events::emit(
        app,
        crate::events::CHAT_NOTICE,
        crate::events::ChatNotice::StopSummary {
            session_id: session_id.to_string(),
        },
    );
    let open = if open_items.is_empty() {
        "No plan items are recorded as open.".to_string()
    } else {
        format!("Open plan items: {}.", open_items.join(" | "))
    };
    all_messages.push(json!({
        "role": "user",
        "content": format!(
            "{CONTEXT_STOP_MARKER}\nThe user stopped this turn from the interface. Tools are \
switched off for this request: do not call one, and do not start new work. Answer immediately \
with a short progress summary and stop — the user wants to know where things stand before \
continuing later. Use exactly these three headings, in this order:\n\
## Plan\n\
what this turn set out to do (one or two lines)\n\
## Done\n\
what is finished and verified\n\
## Not done\n\
what is left, each item with the exact next step so a later turn continues without rediscovering it\n\n\
{open}\nAnswer in the user's language, stay under ~200 words, and write nothing after the last \
section."
        ),
    }));
}

/// Put the plan into a resumable state after a graceful stop.
///
/// A stop that summarizes is not a stop that abandons: the list stays (the next
/// reply picks it up), so this never archives — unlike the hard Stop. Only the
/// interrupted item is released, because nothing runs any more and an
/// `in_progress` row would be a spinner with no process behind it.
fn settle_plan_after_stop_summary(app: &AppHandle, state: &AppState, session_id: &str) {
    match todos::settle_after_stop_summary(app, session_id) {
        Ok(Some(plan)) => {
            log_app_event(
                state,
                "INFO",
                format!(
                    "graceful stop: plan kept for session {session_id}, interrupted item released"
                ),
            );
            // The event name and its `type` field belong to the todo protocol,
            // not to the Stop button: the same payload the hard Stop emits.
            crate::events::emit(app, crate::events::TODO_STATE, plan.payload());
        }
        Ok(None) => {}
        Err(err) => log_app_event(
            state,
            "WARN",
            format!("graceful stop: could not update the todo list of session {session_id}: {err}"),
        ),
    }
}

/// What the output-truncation branch wants the round loop to do.
enum TruncationStep {
    /// The model was asked to continue: go straight back to the top.
    Continue,
    /// The continuation budget is spent: end the turn with the truncated text
    /// the final-answer branch already holds.
    Finish,
}

/// Handle `finish_reason: "length"`.
///
/// The provider cut the response at the output token cap — with thinking models
/// that cap includes the reasoning, so the answer can be empty or cut
/// mid-sentence, and streamed tool-call arguments can be truncated. Ending the
/// turn here silently delivered half an answer; a bounded continuation lets the
/// model pick up where it stopped. Truncated tool calls are never executed (see
/// `tool_round`); the model regenerates them.
fn continue_truncated_round(
    state: &AppState,
    turn: &crate::turn::LlmTurn,
    session_id: &str,
    sr: &StreamResult,
    all_messages: &mut Vec<Value>,
    length_continues: &mut u32,
) -> TruncationStep {
    if *length_continues >= MAX_LENGTH_CONTINUES {
        turn.emit_token(
            "\n\n[System] Output hit the token limit again — ending the turn with the truncated answer.\n\n"
                .to_string(),
        );
        log_app_event(
            state,
            "WARN",
            format!(
                "output truncated by max_tokens, continuation budget spent: session_id={session_id}"
            ),
        );
        return TruncationStep::Finish;
    }
    *length_continues += 1;
    if !sr.content.is_empty() {
        let mut assistant_msg = json!({
            "role": "assistant",
            "content": sr.content,
        });
        if !sr.reasoning_content.is_empty() {
            assistant_msg["reasoning_content"] = json!(sr.reasoning_content);
        }
        all_messages.push(assistant_msg);
    }
    all_messages.push(json!({
        "role": "user",
        "content": format!(
            "{CONTEXT_LENGTH_MARKER}\nThe previous response was cut off by the output token limit \
(finish_reason \"length\"{}). Continue from exactly where it stopped — do not repeat what is already written.",
            if sr.tool_calls.is_empty() {
                String::new()
            } else {
                format!(
                    "; {} truncated tool call(s) were discarded and must be re-issued completely",
                    sr.tool_calls.len()
                )
            }
        ),
    }));
    turn.emit_token(format!(
        "\n\n[System] Output hit the token limit (continuation {length_continues}/{MAX_LENGTH_CONTINUES}) — continuing.\n\n"
    ));
    log_app_event(
        state,
        "WARN",
        format!(
            "output truncated by max_tokens, continuing: session_id={}, continuation={length_continues}, content_chars={}",
            session_id,
            sr.content.chars().count()
        ),
    );
    TruncationStep::Continue
}

pub(crate) async fn run_chat_turn(
    app: AppHandle,
    messages: Vec<ChatMessage>,
    skill_ids: Vec<String>,
    model_override: Option<String>,
    use_agents: Option<bool>,
    // Automatic planning switch, independent of `use_agents`: with it off the
    // main agent answers directly but `call_subagent` stays available.
    auto_plan: Option<bool>,
    // The turn was dictated in the voice capsule (`chat_completion(voiceInput)`).
    from_voice: bool,
    // The base this turn runs on: identity, frozen config, cancel flag,
    // progress snapshot, injection inbox, budget, private MCP pool. Published
    // by `chat_completion`, which also superseded any previous turn of this
    // session.
    turn: Arc<crate::turn::LlmTurn>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let session_id = turn.session_id.clone();
    let turn_id = turn.turn_id.clone();
    // Fresh scratch/deliverable flags for this turn (end-of-turn reminder).
    crate::tools::reset_deliverable_turn(&session_id);
    // A turn that is still winding down keeps polling its own flag —
    // permanently `true` once superseded — so it exits instead of resurrecting.
    let turn_cancelled = turn.cancel_flag();
    // Backstop: the inbox closes on EVERY exit path, including an upstream
    // error or an unwind that never announces an end.
    let _inbox_guard = crate::turn::InboxGuard::new(&turn);

    // From here on the user may push new information into this turn; the
    // inbox is closed (and all undelivered items dropped for the UI to
    // re-send) before the turn announces its end, on every path.

    // The base's configuration: frozen at construction, never re-read live.
    let config = turn.config.clone();
    // Plan mode never delegates: a sub-agent brings its own write tools, so
    // the sub-agent system (and with it the automatic planning pass, which
    // runs missions) stays off for a plan-mode turn.
    let subagents_enabled = use_agents.unwrap_or(false) && !config.plan_mode;
    // Two separate switches: the sub-agent system gates `call_subagent`, the
    // planning switch gates the automatic selection + task plan that runs
    // before every answer. `OrchestrationMode` is the only place that combines
    // them (plus the roster and the bus switch) into what this turn does.
    let orchestration_mode = if subagents_enabled {
        let agents_cfg = agents::load_configured_agents(&state.agents_config_path);
        agents::resolve_orchestration_mode(
            true,
            auto_plan.unwrap_or(true),
            agents_cfg.agents.iter().any(|a| a.enabled),
            agents_cfg.orchestration.mbus_enabled,
        )
    } else {
        agents::OrchestrationMode::Off
    };
    log_event(
        &state,
        "INFO",
        format!(
            "chat_completion started: session_id={}, model={}",
            session_id, config.model
        ),
    );

    // ── Agent orchestration path ──────────────────────────────────────────────
    // Sub-agent missions run first. Their reports are injected into the main
    // agent's context below and the NORMAL completion flow answers the user:
    // the main agent defines the final result, sub-agents never write it.
    // The outcome also carries the selector's choice, so the main session
    // advertises the agents picked for this turn (soft narrowing: every enabled
    // agent stays callable through `call_subagent`).
    let mut orchestration: Option<agents::OrchestrationOutcome> = None;
    log_event(
        &state,
        "INFO",
        format!(
            "orchestration mode: {} (session_id={})",
            orchestration_mode.label(),
            session_id
        ),
    );
    if orchestration_mode.plans() {
        turn.set_phase("planning");
        match agents::orchestrate(
            &app,
            &state,
            &config,
            &messages,
            &session_id,
            turn_cancelled.clone(),
        )
        .await
        {
            Ok(outcome) => orchestration = Some(outcome),
            Err(err) => log_event(
                &state,
                "WARN",
                format!("agent orchestration skipped, answering directly: {err}"),
            ),
        }
        // "Stop" pressed during planning/execution ends the whole turn: the
        // in-flight sub-agents tore themselves down (cli/cloud kill their
        // process trees, the executor skipped the remaining tasks), so the
        // final answer must not run — and the turn flag must NOT be reset
        // here, or the rest of the turn would keep working after the user
        // asked it to stop.
        if turn_cancelled.load(Ordering::SeqCst) {
            log_event(
                &state,
                "INFO",
                format!(
                    "agent orchestration stopped by user: session_id={}",
                    session_id
                ),
            );
            // `emit_done` closes the injection window before announcing
            // the end, so nothing accepted after this point is stranded.
            turn.emit_done();
            return Ok(());
        }
        log_event(
            &state,
            "INFO",
            format!("agent orchestration finished: session_id={}", session_id),
        );
    }

    let prompt = build_prompt_bundle(
        &state,
        &config,
        &messages,
        &skill_ids,
        &session_id,
        subagents_enabled,
    );
    let (mut all_messages, mut summary_coverage, initial_hint_keys) = build_initial_messages(
        &app,
        &state,
        &config,
        &messages,
        &session_id,
        &prompt.system_content,
        &prompt.loaded_skills_content,
        orchestration.as_ref(),
        from_voice,
    );
    let PromptBundle {
        active_skill_dirs,
        skill_evolution_root,
        enabled_agents,
        activated_skills,
        workspace_dir_for_roots,
        ..
    } = prompt;
    let mut active_skill_dirs = active_skill_dirs;
    // Streaming client: no total timeout (a long thinking turn must not die at
    // 300 s), liveness via read_timeout instead. See `build_stream_client`.
    let client = build_stream_client()?;
    // Resolved once per turn so every round and retry of this session carries
    // the same conversation id (and the same custom headers).
    let request_headers = upstream_request_headers(&config, &session_id);

    let active_model = model_override
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| config.model.clone());
    // The request's provider decides the endpoint URL and every vendor-specific
    // field of the request body (see `crate::providers`).
    // The model decides the endpoint when provider profiles are configured
    // (Settings → API): the first matching profile wins, else the default
    // `api_base_url` / `api_key`.
    let endpoint = config.endpoint_for(&active_model);
    let provider = crate::providers::resolve(
        &active_model,
        endpoint.base_url,
        crate::providers::provider_override(&config, &active_model),
    );
    let url = provider.chat_completions_url(endpoint.base_url);

    // Everything the context compressor needs; created once per turn so the
    // summary call uses the same model, headers and cancel flag as the chat.
    let compressor = ContextCompressor {
        app: &app,
        client: &client,
        url: &url,
        api_key: endpoint.api_key,
        model: &active_model,
        headers: &request_headers,
        cancelled: turn_cancelled.as_ref(),
        session_id: Some(session_id.as_str()),
    };

    // Context window for this turn — the switch compression below, every
    // compression pass and the usage gauge all read it, and the base's config
    // is frozen for the turn, so resolving it once is enough.
    let turn_window_tokens =
        resolve_context_window(&config, &active_model, DEFAULT_MODEL_MAX_TOKENS);
    // Compression passes spent in this turn (every path but the reactive one,
    // which carries its own single-use flag). Bounded so a turn whose window
    // is dominated by the static payload cannot summarize once per round; the
    // model-switch pass below spends the first one.
    let mut compressions_this_turn: u32 = 0;
    // Request-only checkpoint note queued by the last compression pass of this
    // turn (`CONTEXT_COMPRESSION_CHECKPOINT_MARKER`); declared before the
    // model-switch pass because that is one of its four producers.
    let mut compression_checkpoint: Option<CompressionCheckpoint> = None;

    // ── Structured turn trace ───────────────────────────────────────────────
    // What the memory layer pointed at, which tools ran, how the turn ended
    // and every compression pass with its checkpoint's fate
    // (`tools::memory::trace`). Created before the model-switch pass below so
    // that compression is traced like the other three. This is the evidence
    // the maintenance pass diagnoses from — without it a pass can tidy the
    // corpus but can never ask "which memory was in front of the model when
    // this turn failed". Only self-evolution keeps one: that is the only mode
    // that reads it.
    let memory_hint_enabled = config.memory_hint
        && config
            .effective_tools()
            .iter()
            .any(|tool| tool == "memory");
    let trace_workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let mut trace = TurnTraceGuard::new(
        trace_workspace_dir.clone(),
        crate::tools::memory::TurnTrace::new(&session_id, &turn_id, &last_user_text(&messages)),
        config.self_evolution_mode && memory_hint_enabled,
    );
    trace.note_keys(&initial_hint_keys);

    // ── Mid-session model switch ────────────────────────────────────────────
    // The provider prefix cache is keyed by model, so the first request after a
    // switch re-prefills the WHOLE transcript cold for the new model: the one
    // change to a live conversation the cache cannot absorb (measured here: 11
    // switches cost 1.15M uncached tokens in 14 days). Two rules follow, both
    // anchored on the model recorded when this conversation started:
    //   * `pin_model` (Settings → Advanced) forbids the switch outright — the
    //     composer greys the picker out, and a turn that still arrives with
    //     another model (an old client, a retry, a hand-made call) is refused
    //     instead of silently re-prefilling everything;
    //   * with the pin off the switch is honoured, but only together with a
    //     compression pass: the new model then starts from one summary block
    //     plus a short verbatim tail, and the persisted coverage keeps it there
    //     for every later turn of this conversation.
    let pinned_model = state
        .db
        .lock()
        .ok()
        .and_then(|db| db::get_session_model(&db, &session_id));
    let switched_model = pinned_model
        .as_deref()
        .is_some_and(|pinned| pinned != active_model)
        // A conversation with no reply yet has nothing to invalidate: the first
        // turn simply records the model it started with.
        && messages.iter().any(|m| m.role == "assistant");
    if switched_model && config.pin_model {
        // `switched_model` proves the pin exists; binding it here keeps the
        // message from ever printing an empty model name.
        if let Some(pinned) = pinned_model.as_deref() {
            return Err(format!(
                "This conversation is pinned to {pinned} (Settings → Advanced → Pin model). Turn \
                 the pin off, or start a new conversation, to switch to {active_model}."
            ));
        }
    }
    if switched_model {
        // `None` = nothing to compress (a history too short to compact), which is
        // no reason to refuse the switch — the re-prefill is already small.
        if let Some(outcome) = compressor
            .compress_for_switch(
                &mut all_messages,
                CONTEXT_KEEP_RECENT_MESSAGES,
                turn_window_tokens,
                &summary_coverage,
            )
            .await
        {
            compressions_this_turn += 1;
            apply_compression_outcome(
                &state,
                &session_id,
                &turn,
                &mut summary_coverage,
                &outcome,
                &mut compression_checkpoint,
                &mut trace,
                "model-switch",
            );
            log_event(
                &state,
                "INFO",
                format!(
                    "model switch compressed the history: session_id={}, {} -> {}, summary_covers={} message(s)",
                    session_id,
                    pinned_model.as_deref().unwrap_or(""),
                    active_model,
                    outcome.covered_messages
                ),
            );
            turn.emit_token(format!(
                "\n\n[System] Model switched to {active_model} — the earlier conversation was \
                 summarized so the new model starts from a compact context (the provider caches \
                 prompts per model, so the raw history would have been re-read in full).\n\n"
            ));
        }
    }
    // Freeze the model of this conversation (the first turn records it too), so
    // the next turn can tell a switch from a continuation.
    if pinned_model.as_deref() != Some(active_model.as_str()) {
        if let Ok(db) = state.db.lock() {
            if let Err(err) = db::set_session_model(&db, &session_id, &active_model) {
                log_event(
                    &state,
                    "WARN",
                    format!("could not record the conversation model: session_id={session_id}, error={err}"),
                );
            }
        }
    }

    // The reactive (context-overflow) compression may retry the request once
    // per turn; the flag keeps that retry from looping. Same pattern for the
    // tool-pairing repair: a provider that rejects the message sequence over
    // tool_call_id pairing gets ONE round-drop retry.
    let mut reactive_compress_used = false;
    // Set when a predictive compression ran but the estimate stayed above the
    // threshold — the static payload (system prompt + tool definitions) is
    // itself near the cap, so further pre-checks would only burn summary
    // calls. Reactive / post-response paths still cover the rest of the turn.
    let mut predictive_compress_saturated = false;
    let mut pairing_repair_used = false;
    // Measured ratio of the provider's reported `prompt_tokens` over our own
    // estimate for the same request (EWMA). `None` until this turn's first
    // response lands; see `scaled_estimate` / `next_prompt_scale`.
    let mut prompt_scale: Option<f32> = None;

    let (mut tools_list, mut mcp_tool_map, mut tools_revision) = build_turn_tools(
        &state,
        &config,
        &active_skill_dirs,
        // A `{skill:<name>}` mention auto-loads the skill, so it can make the
        // skill tools (`skill_read` / `use_skill`) worth advertising even when
        // no skill is selected in the UI.
        !skill_ids.is_empty() || !activated_skills.is_empty(),
        skill_evolution_root.as_deref(),
        &enabled_agents,
        &turn.mcp,
        &session_id,
    )
    .await;

    // Track the final answer and whether the LLM already persisted memory via
    // the `memory` tool, so the automatic fallback doesn't duplicate it.
    let mut final_answer: Option<String> = None;
    let mut memory_tool_called = false;
    // Whether the final answer ended with `[goal:DONE]`: a finished goal is
    // queued for the next maintenance pass like a failed turn.
    let mut goal_done_marker = false;

    // The per-step pointer for the next request (rebuilt after every tool
    // round, request-only — see `CONTEXT_MEMORY_STEP_MARKER`).
    let mut step_memory_note: Option<String> = None;
    // Caps and dedupe state so a long tool loop cannot drain the entire memory
    // corpus into `trace.injected` via repeated `exclude_keys` queries.
    let mut round_hint_triggers: u32 = 0;
    let mut round_hint_keys_added: usize = 0;
    let mut last_round_hint_query = String::new();

    // Skills loaded dynamically during this turn (the model can request the
    // same skill again in a later tool-call round of the same turn).
    let mut loaded_this_turn: std::collections::HashSet<String> = std::collections::HashSet::new();
    // How many times this turn has been held open for background results.
    let mut background_hold_rounds: u32 = 0;
    // Goal-loop continuations this turn (todo list still unfinished).
    let mut goal_nudges: u32 = 0;
    // Failed-round nudges this turn (a final answer after a failed tool round,
    // with no open todo plan to keep the turn going).
    let mut failure_nudges: u32 = 0;
    // The failed steps of the most recent tool round, as `(tool, failure
    // line)`: what the failed-round nudge names. Replaced after every round —
    // a clean round leaves it empty — and read only by that nudge.
    let mut last_round_failures: Vec<(String, String)> = Vec::new();
    // Whether a `timer_set` call succeeded in this turn. Only then do the
    // session's pending timers mean "the model is waiting on one" for the
    // goal loop (see `goal_suspension`).
    let mut timer_armed_this_turn = false;
    // Whether the one-shot end-of-turn deliverable reminder has fired.
    let mut deliverable_hinted = false;
    // Continuations after a `finish_reason: "length"` truncation.
    let mut length_continues: u32 = 0;
    // The goal loop only applies while the todos tool is part of the payload
    // (same condition as the TODOS guidance block above).
    let todos_tool_enabled = config
        .selected_tools
        .iter()
        .any(|t| t == "todo_list" || t == "todo");
    // Only advertise the timer-based wait path when the tool can be called.
    let timer_tool_enabled = config.selected_tools.iter().any(|t| t == "timer");

    // ── Turn budget & tool failure guard ────────────────────────────────────
    // The loop below is model-driven: it repeats for as long as the reply
    // carries tool calls. The base's `TurnBudget` bounds that (rounds + tool
    // calls) and `ToolFailureGuard` disables a tool for the rest of the
    // session after repeated failures. Both limits come from the base's
    // frozen config (Settings → Advanced); `0` means "no limit".
    let failure_limit = config
        .tool_failure_limit
        .min(turn_guard::MAX_TOOL_FAILURE_LIMIT);
    let guard = &state.tool_guard;
    // `budget_stop` is set once a limit is spent; `wrap_up` marks the single
    // final request that goes out with `tool_choice: "none"`, and `wrap_up_cause`
    // remembers WHY it happened — a spent budget and the user's Stop want
    // different instructions, fallbacks and plan handling.
    let mut budget_stop: Option<turn_guard::BudgetStop> = None;
    let mut wrap_up = false;
    let mut wrap_up_cause: Option<WrapUpCause> = None;

    // ── Tools disabled by earlier turns ─────────────────────────────────────
    // The failure guard remembers its verdict per session, so a tool that hit
    // the limit in an earlier turn is not offered again. The snapshot is taken
    // ONCE per turn on purpose: `tools` sits in front of the messages in the
    // rendered prompt, so adding or removing a definition mid-turn would move
    // every following token and throw away the KV / prefix cache the previous
    // rounds built. Tools that get disabled *during* this turn therefore stay
    // advertised until the next turn; their calls are refused in the tool loop
    // below (`blocked_notice`) instead of being hidden.
    let disabled_at_turn_start = guard.disabled_tools(&session_id);
    let drop_disabled_tools = |list: &mut Vec<Value>| {
        if disabled_at_turn_start.is_empty() {
            return;
        }
        list.retain(|tool| {
            tool["function"]["name"]
                .as_str()
                .map(|name| !disabled_at_turn_start.contains(name))
                .unwrap_or(true)
        });
    };
    drop_disabled_tools(&mut tools_list);

    loop {
        // ── Stop pressed while the last round was winding down? ──────────────
        // The cancel flag is only polled inside the tool loop and by the
        // stream, so a turn that was executing a foreground tool (or sat in a
        // confirmation wait) can reach this boundary seconds after the user
        // pressed Stop. Ending here, BEFORE the request-boundary drains below,
        // is what keeps a dead turn from announcing deliveries the model will
        // never see: the drains emit `chat-injected`, which is heard by
        // whatever conversation the user has opened in the meantime. The
        // queued injections are dropped with the window (`InjectionWindow`)
        // and the UI re-sends them as a normal next-turn message.
        if turn_cancelled.load(Ordering::SeqCst) {
            break;
        }

        // ── Tool registry changed during this turn? ──────────────────────────
        // `mcp_self` can create and enable a server while the turn is running,
        // and `plugin` action "reload" re-reads the plugin manifests.
        // Rebuilding the payload before the next request is what makes the new
        // tools callable *now*; without it the model would have to wait for the
        // next conversation turn, which reads like "the server was created but
        // its tools do not exist".
        let registry_revision = (state.mcp_revision(), state.plugins.revision());
        if registry_revision != tools_revision {
            let rebuilt = build_turn_tools(
                &state,
                &config,
                &active_skill_dirs,
                !skill_ids.is_empty(),
                skill_evolution_root.as_deref(),
                &enabled_agents,
                &turn.mcp,
                &session_id,
            )
            .await;
            tools_list = rebuilt.0;
            mcp_tool_map = rebuilt.1;
            tools_revision = rebuilt.2;
            // A rebuild resurrects every tool the session disabled in an
            // earlier turn; the snapshot taken at turn start still applies.
            drop_disabled_tools(&mut tools_list);
            log_event(
                &state,
                "INFO",
                format!(
                    "Tool payload rebuilt mid-turn: session_id={}, revision={registry_revision:?}, tools={}",
                    session_id,
                    tools_list.len()
                ),
            );
        }

        // Sanitize tool call pairs before each request to prevent the API error:
        // "Messages with role 'tool' must be a response to a preceding message with 'tool_calls'"
        // The strict variant validates the exact shape DashScope enforces
        // (responses adjacent to their assistant, one per id), so a sequence
        // the provider would reject is cleaned here instead of failing the
        // request.
        provider.sanitize_tool_pairs(&mut all_messages);

        // ── Mid-turn injections ──────────────────────────────────────────────
        // The only safe place for new user text is a request boundary: see
        // `deliver_injections`.
        deliver_injections(&app, &state, &turn, &session_id, &mut all_messages);

        // ── Background task results ──────────────────────────────────────────
        // Late output arrives at a request boundary as a `user` message: see
        // `deliver_background_results`.
        deliver_background_results(&app, &state, &turn, &session_id, &mut all_messages);

        // ── Turn budget ──────────────────────────────────────────────────────
        // Count the request that is about to be sent. When the round or
        // tool-call budget is spent the turn does not die mid-flight: one last
        // request goes out with `tool_choice: "none"`, so the model has to
        // answer with what it already collected instead of asking for more.
        if budget_stop.is_none() {
            budget_stop = turn.begin_round();
        }
        // Two things can turn the coming request into the turn's last one: a
        // spent budget, or the user pressing Stop and asking for a progress
        // summary (the Stop button's second option).
        if !wrap_up {
            if let Some(cause) = decide_wrap_up(budget_stop, turn.stop_summary_requested()) {
                wrap_up = true;
                wrap_up_cause = Some(cause);
                match cause {
                    WrapUpCause::Budget => {
                        if let Some(stop) = budget_stop {
                            announce_budget_stop(
                                &app,
                                &state,
                                &turn,
                                &session_id,
                                stop,
                                &mut all_messages,
                            );
                        }
                    }
                    WrapUpCause::StopRequest => {
                        announce_stop_summary(&app, &state, &turn, &session_id, &mut all_messages);
                    }
                }
            }
        }

        // Context window used for the usage gauge (`Tokens: X / Y`) and the
        // compression threshold. Same resolver as sub-agents: only the
        // per-model window counts, never an output-token cap.
        let effective_max_tokens = turn_window_tokens;

        // ── Reasoning replay trim ───────────────────────────────────────────
        // A thinking model sends every earlier round's `reasoning_content`
        // back with the next request, and in a long turn that is the bulk of
        // the prompt. `reasoning_replay_keep_rounds` keeps the newest rounds
        // verbatim and blanks the rest — blanked, not deleted: a provider that
        // requires the key rejects a message without it (see
        // `providers::ensure_reasoning_passthrough`).
        //
        // A blanking changes bytes at the oldest blanked message, so the
        // provider's prefix cache holds up to there and re-prefills what
        // follows. The gate is what keeps that affordable: only a batch of
        // at least `REASONING_TRIM_MIN_BLANKABLE_CHARS` characters, in a
        // prompt of at least `REASONING_TRIM_MIN_PROMPT_TOKENS`, is cut —
        // roughly every 8 rounds at this repo's traffic, so a cut re-prefills
        // ~12 rounds instead of a whole context.
        if let Some(keep_rounds) = config.reasoning_replay_keep_rounds {
            let keep_rounds = keep_rounds as usize;
            let before_trim = estimate_prompt_tokens(&all_messages, &tools_list);
            if before_trim >= REASONING_TRIM_MIN_PROMPT_TOKENS {
                let (blankable, chars) = blankable_reasoning(&all_messages, keep_rounds);
                if blankable > 0 && chars >= REASONING_TRIM_MIN_BLANKABLE_CHARS {
                    let (blanked, chars) = trim_old_reasoning(&mut all_messages, keep_rounds);
                    log_event(
                        &state,
                        "INFO",
                        format!(
                            "reasoning replay trimmed: session_id={}, keep_rounds={}, blanked_messages={}, blanked_chars={}, prompt_estimate_before={}, prompt_estimate_after={}",
                            session_id,
                            keep_rounds,
                            blanked,
                            chars,
                            before_trim,
                            estimate_prompt_tokens(&all_messages, &tools_list),
                        ),
                    );
                }
            }
        }

        // ── Predictive compression pre-check ────────────────────────────────
        // The post-response ratio check can only fire once a request came
        // back with usage figures. A single request carrying large tool
        // results can still jump past the window and be rejected outright.
        // Estimate the prompt size (CJK-aware, tools payload included — see
        // estimate_text_tokens) and compress BEFORE sending when the estimate
        // approaches the cap.
        if !predictive_compress_saturated
            && compressions_this_turn < CONTEXT_MAX_COMPRESSIONS_PER_TURN
        {
            let raw_prompt_estimate = estimate_prompt_tokens(&all_messages, &tools_list);
            // The raw estimate is corrected by the measured scale once a
            // response of this turn reported real usage (see `prompt_scale`).
            let estimated_prompt_tokens = scaled_estimate(raw_prompt_estimate, prompt_scale);
            let precheck_threshold =
                (effective_max_tokens as f32 * CONTEXT_PRECHECK_RATIO) as usize;
            if estimated_prompt_tokens >= precheck_threshold {
                if let Some(outcome) = compressor
                    .compress(
                        &mut all_messages,
                        CONTEXT_KEEP_RECENT_MESSAGES,
                        effective_max_tokens,
                        &summary_coverage,
                    )
                    .await
                {
                    compressions_this_turn += 1;
                    apply_compression_outcome(
                        &state,
                        &session_id,
                        &turn,
                        &mut summary_coverage,
                        &outcome,
                        &mut compression_checkpoint,
                        &mut trace,
                        "predictive",
                    );
                    log_event(
                        &state,
                        "INFO",
                        format!(
                            "predictive context compression: session_id={}, estimated_prompt_tokens={}, raw_estimate={}, scale={:?}, max_tokens={}",
                            session_id,
                            estimated_prompt_tokens,
                            raw_prompt_estimate,
                            prompt_scale,
                            effective_max_tokens
                        ),
                    );
                    // If the estimate is still above the threshold after
                    // summarizing everything summarizable, the remaining bulk
                    // is static — stop pre-checking this turn.
                    if scaled_estimate(
                        estimate_prompt_tokens(&all_messages, &tools_list),
                        prompt_scale,
                    ) >= precheck_threshold
                    {
                        predictive_compress_saturated = true;
                        log_event(
                            &state,
                            "WARN",
                            format!(
                                "predictive compression saturated (static payload dominates the window): session_id={session_id}"
                            ),
                        );
                    }
                }
            }
        }

        // The estimate of exactly what this request sends — the anchor the
        // measured scale is updated from once the provider reports usage.
        let sent_estimate = estimate_prompt_tokens(&all_messages, &tools_list);
        let mut req_body = json!({
            "model": active_model,
            "messages": all_messages,
            "stream": true,
            "stream_options": { "include_usage": true }
        });
        // The per-step memory pointer, at the very tail of the request and
        // only in the request: it is not in `all_messages`, so it never
        // enters the stored history nor accumulates across rounds, and being
        // last it moves no byte of the cached prefix.
        if let Some(note) = &step_memory_note {
            if let Some(messages) = req_body["messages"].as_array_mut() {
                messages.push(json!({
                    "role": "system",
                    "content": format!("{CONTEXT_MEMORY_STEP_MARKER}\n{note}")
                }));
            }
        }
        // The compression checkpoint: also request-only, also at the very
        // tail. Unlike the pointer inside the summary framing it is issued at
        // the moment of the cut, and it names a first move (`history_recall`
        // action `recent`) next to the archive key. It rides the next
        // `CONTEXT_COMPRESSION_CHECKPOINT_REQUESTS` requests and is dropped
        // earlier as soon as the model answers with a recall call (below).
        // `requests_left` is spent when a response comes back without one —
        // not here: the last request carrying the note still gets its answer
        // checked before the note is declared lapsed.
        if let Some(checkpoint) = compression_checkpoint.as_mut() {
            if let Some(messages) = req_body["messages"].as_array_mut() {
                messages.push(json!({
                    "role": "system",
                    "content": format!(
                        "{CONTEXT_COMPRESSION_CHECKPOINT_MARKER}\n{}",
                        checkpoint.note
                    )
                }));
            }
            checkpoint.shown = checkpoint.shown.saturating_add(1);
            trace.note_compression_shown(checkpoint.trace_index);
        }
        // Never strip `tools` from a request. The array is rendered in front of
        // the messages, so removing it would move every following token and
        // throw away the whole prompt cache for this request. The wrap-up
        // request keeps the identical list and only flips `tool_choice` to
        // "none", which forbids calling them while the prefix stays cached.
        if !tools_list.is_empty() {
            req_body["tools"] = json!(tools_list);
            req_body["tool_choice"] = if wrap_up {
                json!("none")
            } else {
                json!("auto")
            };
        }
        // The Tools panel's "Parallel tool calls" switch, on the wire: the same
        // predicate that decides whether the system prompt advertises batching.
        apply_parallel_tool_calls(
            &mut req_body,
            config.parallel_tools && config.max_parallel_tools > 1,
        );
        if let Some(temp) = config.model_settings.temperature {
            req_body["temperature"] = json!(temp);
        }
        if let Some(top_p) = config.model_settings.top_p {
            req_body["top_p"] = json!(top_p);
        }
        apply_completion_token_limit(
            &mut req_body,
            config.model_settings.max_complete_tokens,
            config.model_settings.max_tokens,
        );
        provider.shape_request(
            &mut req_body,
            &crate::providers::RequestContext {
                config: &config,
                model: &active_model,
                base_url: endpoint.base_url,
            },
        );

        let started_at = std::time::Instant::now();
        let request_snapshot = req_body.clone();

        turn.set_phase("answering");
        let result = stream_request(
            &app,
            &client,
            &url,
            endpoint.api_key,
            req_body,
            &turn_cancelled,
            Some(effective_max_tokens),
            &request_headers,
            Some(&session_id),
            Some(&turn_id),
            Some(turn.as_ref()),
        )
        .await;

        let duration_ms = started_at.elapsed().as_millis() as i64;

        log_request_round(
            &app,
            &session_id,
            &active_model,
            request_snapshot,
            result.clone(),
            duration_ms,
        );
        let sr = match result {
            Ok(sr) => sr,
            // A rejected wrap-up request (some gateways refuse
            // `tool_choice: "none"`) must not fail the whole turn: close it with
            // the answer the model already produced instead of an error.
            Err(err) if wrap_up => {
                log_event(
                    &state,
                    "WARN",
                    format!(
                        "wrap-up request failed, ending the turn: session_id={}, error={err}",
                        session_id
                    ),
                );
                final_answer = Some(wrap_up_fallback(wrap_up_cause).to_string());
                if wrap_up_cause == Some(WrapUpCause::StopRequest) {
                    // The summary never happened, but the turn is over and the
                    // plan still has to be resumable: release the interrupted
                    // item, keep the list.
                    settle_plan_after_stop_summary(&app, &state, &session_id);
                }
                break;
            }
            Err(err) => {
                // ── Reactive compression (context-overflow recovery) ────────
                // Last line of defense, mirroring Claude Code's 413 recovery:
                // a provider that hard-rejects an over-window request instead
                // of streaming an answer. Compress with a smaller keep-window
                // and retry once — the flag keeps the retry from looping.
                if !reactive_compress_used && is_context_overflow_error(&err) {
                    reactive_compress_used = true;
                    log_event(
                        &state,
                        "WARN",
                        format!(
                            "context overflow from provider, compressing and retrying once: session_id={}, error={err}",
                            session_id
                        ),
                    );
                    if let Some(outcome) = compressor
                        .compress(
                            &mut all_messages,
                            CONTEXT_REACTIVE_KEEP_RECENT_MESSAGES,
                            turn_window_tokens,
                            &summary_coverage,
                        )
                        .await
                    {
                        compressions_this_turn += 1;
                        apply_compression_outcome(
                            &state,
                            &session_id,
                            &turn,
                            &mut summary_coverage,
                            &outcome,
                            &mut compression_checkpoint,
                            &mut trace,
                            "reactive",
                        );
                        continue;
                    }
                }

                // ── Reactive pairing repair (tool-id mismatch recovery) ─────
                // A strict provider (DashScope) can 400 the request because a
                // `tool` response does not sit in the block of the assistant
                // that declared its id. Our own construction keeps each round
                // adjacent by design, so the offending block is either a
                // construction bug or something a relay mangled on the way
                // through. Dropping the reported round and retrying once keeps
                // the turn alive: the model loses that round's results but
                // re-plans from everything before it. Without the repair this
                // error killed the whole turn ("…does not match the
                // tool_call_id…: messages: message[24]").
                if !pairing_repair_used && is_tool_pairing_error(&err) {
                    pairing_repair_used = true;
                    let focus = reported_message_index(&err);
                    // The message map is the only forensic record of the
                    // rejected sequence — `request_body` is deliberately not
                    // persisted in the monitor.
                    log_event(
                        &state,
                        "WARN",
                        format!(
                            "tool-pairing request rejected, attempting repair: session_id={}, \
                             focus={:?}, error={err}\n{}",
                            session_id,
                            focus,
                            message_id_map(&all_messages),
                        ),
                    );
                    if drop_tool_round(&mut all_messages, focus) {
                        log_event(
                            &state,
                            "INFO",
                            format!(
                                "tool round dropped for the pairing retry: session_id={session_id}"
                            ),
                        );
                        continue;
                    }
                }
                return Err(err);
            }
        };

        // A recall tool call in this response is the checkpoint being obeyed:
        // stop repeating the note. Without one, this response spent a request
        // of the note's budget; once the last one went unanswered the note
        // lapses. Both outcomes are logged and recorded in the turn trace —
        // that ratio (`obeyed` against `lapsed`/`unresolved`) is the
        // acceptance metric for the recall guidance.
        if let Some(checkpoint) = compression_checkpoint.take() {
            if let Some(by) = recall_call_label(&sr.tool_calls) {
                log_event(
                    &state,
                    "INFO",
                    format!(
                        "compression checkpoint obeyed: session_id={session_id}, shown={} request(s), by={by}",
                        checkpoint.shown
                    ),
                );
                trace.note_compression_obeyed(checkpoint.trace_index, &by);
            } else {
                let mut checkpoint = checkpoint;
                checkpoint.requests_left = checkpoint.requests_left.saturating_sub(1);
                if checkpoint.requests_left == 0 {
                    log_event(
                        &state,
                        "INFO",
                        format!(
                            "compression checkpoint lapsed without a recall call: session_id={session_id}, shown={} request(s)",
                            checkpoint.shown
                        ),
                    );
                    trace.note_compression_lapsed(checkpoint.trace_index);
                } else {
                    compression_checkpoint = Some(checkpoint);
                }
            }
        }

        // Turn-scoped usage totals for the live snapshot (the footer the
        // frontend sums from `chat-usage`); a re-attaching webview seeds the
        // same figures instead of restarting from zero.
        // The provider's reported `prompt_tokens` is ground truth for the body
        // that was just sent, so each response re-calibrates the estimator's
        // scale before the next round's pre-check reads it.
        prompt_scale = next_prompt_scale(prompt_scale, sr.prompt_tokens, sent_estimate);
        turn.record_usage(
            sr.prompt_tokens as u64,
            sr.completion_tokens as u64,
            sr.cached_tokens.map(|cached| cached as u64),
        );

        let total_tokens = sr.prompt_tokens.saturating_add(sr.completion_tokens);
        let ratio = total_tokens as f32 / effective_max_tokens as f32;
        let mut compressed_this_turn = false;
        if ratio >= CONTEXT_COMPRESSION_THRESHOLD
            && compressions_this_turn < CONTEXT_MAX_COMPRESSIONS_PER_TURN
        {
            if let Some(outcome) = compressor
                .compress(
                    &mut all_messages,
                    CONTEXT_KEEP_RECENT_MESSAGES,
                    turn_window_tokens,
                    &summary_coverage,
                )
                .await
            {
                compressions_this_turn += 1;
                apply_compression_outcome(
                    &state,
                    &session_id,
                    &turn,
                    &mut summary_coverage,
                    &outcome,
                    &mut compression_checkpoint,
                    &mut trace,
                    "post-response",
                );
                log_event(
                    &state,
                    "INFO",
                    format!(
                        "session context compressed: session_id={}, total_tokens={}, max_tokens={}, ratio={:.3}, summary_covers={} message(s)",
                        session_id, total_tokens, effective_max_tokens, ratio, outcome.covered_messages
                    ),
                );
                turn.emit_token("\n\n[System] Context compressed (older messages summarized) and persisted for next turns.\n\n"
                        .to_string());
                compressed_this_turn = true;
            }
        }

        if sr.finish_reason == "cancelled" {
            break;
        }

        // ── Tool-round determination ─────────────────────────────────────────
        // A round is authoritative in two dialects: the standard
        // `finish_reason: "tool_calls"`, and relays that stream the calls but
        // close the chunk stream with "stop" (or no finish_reason at all).
        // Dropping the accumulated calls on the non-standard dialects ended
        // the turn mid-task without a tool ever running — execute the round
        // instead, and log when the dialect was non-standard so the relay can
        // be identified in app.log. "length" is excluded: cut-off arguments
        // are regenerated by the continuation below, never executed.
        let tool_round = !sr.tool_calls.is_empty()
            && (sr.finish_reason == "tool_calls"
                || sr.finish_reason == "stop"
                || sr.finish_reason.is_empty());
        if tool_round && sr.finish_reason != "tool_calls" {
            log_event(
                &state,
                "WARN",
                format!(
                    "tool calls arrived with finish_reason '{}', executing the round anyway: session_id={}, calls={}",
                    if sr.finish_reason.is_empty() { "(none)" } else { &sr.finish_reason },
                    session_id,
                    sr.tool_calls.len()
                ),
            );
        }

        // ── Wrap-up answer ───────────────────────────────────────────────────
        // The budget was spent (or the user asked to stop) before this request,
        // so it went out with `tool_choice: "none"`: whatever comes back is the
        // answer for this turn. Never hold the turn open again for background
        // results here — that is what `background_hold_rounds` would otherwise
        // do.
        if wrap_up {
            let text = strip_control_markers(&sr.content);
            final_answer = Some(if text.trim().is_empty() {
                wrap_up_fallback(wrap_up_cause).to_string()
            } else {
                text
            });
            // This request went out without tools, so the model could not
            // have advanced the list whatever it wrote: a plan that is still
            // open ends the turn here, and must say so. The goal loop below
            // is never reached on this path, and without this notice a
            // budget-exhausted turn left a normal-looking answer over a
            // half-finished plan with nothing running — the silent stop the
            // nudge bound already reports.
            if wrap_up_cause == Some(WrapUpCause::StopRequest) {
                // A stop that summarizes does not abandon the plan: the list
                // stays, and the next reply resumes it. Only the interrupted
                // item is released — nothing is running any more, so an
                // `in_progress` item would be a spinner with no process behind
                // it.
                settle_plan_after_stop_summary(&app, &state, &session_id);
            } else if todos_tool_enabled {
                let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
                let unfinished = unfinished_count(&workspace_dir, &session_id);
                if unfinished > 0 {
                    turn.emit_token(format!(
                        "\n\n[System] Turn budget exhausted: {unfinished} item(s) are still unfinished. \
Nothing is running now — reply to continue, and the plan resumes on the next turn.\n\n"
                    ));
                    log_event(
                        &state,
                        "WARN",
                        format!(
                            "turn budget exhausted with unfinished todos: session_id={session_id}, \
unfinished={unfinished}"
                        ),
                    );
                }
            }
            break;
        }

        // ── Output-truncation continuation ──────────────────────────────────
        // `finish_reason: "length"` means the provider cut the response at the
        // output token cap — with thinking models that cap includes the
        // reasoning, so the answer can be empty or cut mid-sentence, and
        // streamed tool-call arguments can be truncated. Ending the turn here
        // silently delivered half an answer; a bounded continuation lets the
        // model pick up where it stopped. Truncated tool calls are never
        // executed (see `tool_round`); the model regenerates them.
        if sr.finish_reason == "length" {
            if let TruncationStep::Continue =
                continue_truncated_round(&state, &turn, &session_id, &sr, &mut all_messages, &mut length_continues)
            {
                continue;
            }
        }

        // After compression, the previous response was generated against the
        // full (uncompressed) context. If that response was a final answer
        // (no tool calls), the task is *not* yet finished — re-enter the loop
        // so the LLM can re-evaluate against the compressed context and
        // continue. When the response carries tool calls, fall through to
        // execute them; the next iteration will naturally use the compressed
        // context.
        //
        // A reply that already ended with a control marker is the exception:
        // the model has just declared the goal reached (or that it is waiting
        // on an event). It is not asked to answer again: the re-answer usually
        // repeats neither the work nor the marker, and the goal loop then read
        // that marker-less "continue" as unfinished work and nudged once more
        // after a declared end.
        if compressed_this_turn && !tool_round && !has_trailing_control_marker(&sr.content) {
            if !sr.content.is_empty() {
                let mut assistant_msg = json!({
                    "role": "assistant",
                    "content": sr.content,
                });
                if !sr.reasoning_content.is_empty() {
                    assistant_msg["reasoning_content"] = json!(sr.reasoning_content);
                }
                all_messages.push(assistant_msg);
            }
            all_messages.push(json!({
                "role": "user",
                "content": format!(
                    "{CONTEXT_CONTINUE_MARKER}\nContext was just compressed to free up space. The session summary is a lossy record: before you continue, review the session's earlier memory instead of trusting it alone — call the `history_recall` tool (`recent` lists this session's stored messages; `read`/`grep` fetch a detail) or read the `session-archive-*` entries in `memory` scope `session` — and verify any earlier instruction, path, command or number you rely on. Then continue the task if it is not yet complete; otherwise provide your final answer."
                ),
            }));
            log_event(
                &state,
                "INFO",
                format!(
                    "context compressed — re-calling LLM to continue task: session_id={}",
                    session_id
                ),
            );
            continue;
        }
        if compressed_this_turn && !tool_round {
            let text = strip_control_markers(&sr.content);
            log_event(
                &state,
                "INFO",
                format!(
                    "context compressed after a declared goal end — finishing the turn: session_id={}",
                    session_id
                ),
            );
            // A `[WAIT_EVT: …]` end still prints why the plan is on hold, the
            // same notice the goal loop's suspension path prints.
            if let Some(reason) = wait_evt_reason(&sr.content) {
                let pending_timers = app
                    .state::<crate::tools::timer::TimerRegistry>()
                    .count_for_session(&session_id);
                if let Some(notice) = goal_suspension(
                    timer_armed_this_turn,
                    pending_timers,
                    Some(reason.as_str()),
                ) {
                    turn.emit_token(format!("\n\n{notice}\n\n"));
                }
                log_event(
                    &state,
                    "INFO",
                    format!(
                        "goal loop suspended after compression: session_id={session_id}, wait_evt={reason}"
                    ),
                );
            }
            // Same rule as the no-marker path below: never close the
            // transcript on a marker-only bubble.
            if text.trim().is_empty() {
                let err = "the model returned an empty reply, so the turn stopped before producing an answer"
                    .to_string();
                turn.emit_error(&err);
                return Err(err);
            }
            goal_done_marker = trailing_goal_marker(&sr.content);
            final_answer = Some(text);
            break;
        }

        if !tool_round {
            // A background task started earlier in this turn may produce its
            // result only after this answer was generated. Delivering a final
            // answer that ignores that output would be wrong, so the turn is
            // held open: the text is kept as an interim assistant message, the
            // results are drained at the top of the next iteration and the
            // model gets one more request to incorporate them.
            if background_hold_rounds < BACKGROUND_HOLD_MAX_ROUNDS
                && !turn_cancelled.load(Ordering::SeqCst)
                && state.background_tasks.unsettled(&session_id) > 0
            {
                let pending = state.background_tasks.unsettled(&session_id);
                if !sr.content.is_empty() {
                    let mut assistant_msg = json!({
                        "role": "assistant",
                        "content": sr.content,
                    });
                    if !sr.reasoning_content.is_empty() {
                        assistant_msg["reasoning_content"] = json!(sr.reasoning_content);
                    }
                    all_messages.push(assistant_msg);
                }
                background_hold_rounds += 1;
                log_event(
                    &state,
                    "INFO",
                    format!(
                        "holding turn for background tasks: session_id={}, pending={}, round={}",
                        session_id, pending, background_hold_rounds
                    ),
                );
                crate::events::emit(
                    &app,
                    crate::events::BACKGROUND_WAITING,
                    crate::events::BackgroundWaiting {
                        session_id: session_id.clone(),
                        pending,
                        round: Some(background_hold_rounds),
                    },
                );
                state
                    .background_tasks
                    .wait_until_idle(&session_id, Duration::from_secs(BACKGROUND_HOLD_WAIT_SECS))
                    .await;
                continue;
            }

            if state.background_tasks.unsettled(&session_id) > 0 {
                // Held as long as allowed: drop the rest instead of hanging
                // the turn forever.
                let cancelled = state.background_tasks.cancel_session(&session_id);
                log_event(
                    &state,
                    "WARN",
                    format!(
                        "background hold budget exhausted: session_id={}, cancelled={}",
                        session_id,
                        cancelled.len()
                    ),
                );
                // Tell the UI now: these tasks never get a runner report the
                // user could see (the turn is ending right after).
                for snapshot in cancelled {
                    crate::events::emit(&app, crate::events::BACKGROUND_TASK_STATE, snapshot);
                }
            }

            // ── Goal loop ────────────────────────────────────────────────────
            // With the todos tool enabled, a final answer does not end the
            // turn while the session's list still has unfinished items: the
            // model is nudged back to work (bounded), and it ends the turn
            // explicitly by writing [goal:DONE] into its final answer —
            // either because the goal is fully reached, or because it is
            // blocked and needs the user.
            let mut goal_suspended = false;
            // Whether an open todo plan keeps the turn going (the goal loop
            // above): the failed-round nudge below stands down when it does.
            let mut plan_open = false;
            if todos_tool_enabled
                && !trailing_goal_marker(&sr.content)
                && goal_nudges < GOAL_LOOP_MAX_NUDGES
            {
                let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
                let fresh_list = todos::active_list_snapshot(&workspace_dir, &session_id)
                    .ok()
                    .flatten();
                let unfinished = fresh_list
                    .as_ref()
                    .map(|list| list.pending + list.in_progress > 0)
                    .unwrap_or(false);
                if unfinished {
                    plan_open = true;
                    // ── Suspensions ──────────────────────────────────────────
                    // Two situations must NOT be turned into a nudge:
                    // * a delay timer armed in THIS turn — the model is waiting
                    //   for the notification that timer will inject, so the
                    //   remaining items are intentionally on hold (a timer left
                    //   over from an earlier turn does not count: see
                    //   `goal_suspension`);
                    // * an explicit `[WAIT_EVT: …]` declaration — the same
                    //   wait, but for a signal the app cannot schedule.
                    // Both end the turn here. The todo block is re-injected
                    // with the next turn, so the plan resumes by itself.
                    let pending_timers = app
                        .state::<crate::tools::timer::TimerRegistry>()
                        .count_for_session(&session_id);
                    let wait_reason = wait_evt_reason(&sr.content);
                    let suspension = goal_suspension(
                        timer_armed_this_turn,
                        pending_timers,
                        wait_reason.as_deref(),
                    );

                    if let Some(notice) = suspension {
                        goal_suspended = true;
                        turn.emit_token(format!("\n\n{notice}\n\n"));
                        log_event(
                            &state,
                            "INFO",
                            format!(
                                "goal loop suspended: session_id={session_id}, \
pending_timers={pending_timers}, wait_evt={}",
                                wait_reason.as_deref().unwrap_or("none")
                            ),
                        );
                    } else {
                        goal_nudges += 1;
                        if !sr.content.is_empty() {
                            let mut assistant_msg = json!({
                                "role": "assistant",
                                "content": sr.content,
                            });
                            if !sr.reasoning_content.is_empty() {
                                assistant_msg["reasoning_content"] = json!(sr.reasoning_content);
                            }
                            all_messages.push(assistant_msg);
                        }
                        // Re-render from the FRESH snapshot: the model may have
                        // just completed items through the todos tool, so the
                        // block injected at turn start is stale.
                        let list_block = fresh_list
                            .as_ref()
                            .and_then(|list| todos::render_list_block(list))
                            .unwrap_or_else(|| {
                                "The active todo list still has unfinished items.".to_string()
                            });
                        let wait_hint = if timer_tool_enabled {
                            WAIT_EVT_TIMER
                        } else {
                            WAIT_EVT_PLAIN
                        };
                        all_messages.push(json!({
                            "role": "user",
                            "content": format!(
                                "{CONTEXT_GOAL_MARKER}\nYour final answer did not end the turn: the todo \
list still has unfinished items.\n\n{list_block}\n\nContinue working on them now — use your tools, \
and keep the list updated as you go. End your reply with [goal:DONE] \
only when every item is done, or when you are blocked and need the user.\n\n{wait_hint}"
                            ),
                        }));
                        turn.emit_token(format!(
                            "\n\n[System] Todo list still has unfinished items (continuation {goal_nudges}/{GOAL_LOOP_MAX_NUDGES}) — continuing.\n\n"
                        ));
                        log_event(
                            &state,
                            "INFO",
                            format!(
                                "goal loop: todo list unfinished, continuing: session_id={}, nudge={goal_nudges}",
                                session_id
                            ),
                        );
                        continue;
                    }
                }
            } else if todos_tool_enabled && !trailing_goal_marker(&sr.content) {
                // The bound, not the goal, stopped the loop. Falling through
                // silently left a normal-looking answer over a half-finished
                // plan and nothing running — the "it stopped for no reason"
                // failure again, this time with a counter nobody can see. Say
                // it in the transcript and in the log; the next message
                // resumes the plan, so the bound stays a pause, not a dead end.
                let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
                let unfinished = unfinished_count(&workspace_dir, &session_id);
                if unfinished > 0 {
                    plan_open = true;
                    turn.emit_token(format!(
                        "\n\n[System] Goal loop stopped: {unfinished} item(s) are still unfinished \
after {GOAL_LOOP_MAX_NUDGES} continuations in this turn. Nothing is running now — reply to \
continue, and the plan resumes on the next turn.\n\n"
                    ));
                    log_event(
                        &state,
                        "WARN",
                        format!(
                            "goal loop bound reached: session_id={session_id}, \
nudges={goal_nudges}, unfinished={unfinished}"
                        ),
                    );
                }
            }

            // ── Failed-round nudge (no open todo plan) ──────────────────────
            // With an open todo plan the goal loop above keeps the turn going.
            // Without one — the todos tool not in the payload, or no list
            // open — a final answer right after a failed tool round used to
            // end the turn on the spot: one timeout or one non-zero exit, and
            // the conversation was "completed" with that step never done and
            // never mentioned. One bounded nudge names the failure and lets
            // the model retry it properly, take another route, or say what is
            // blocking it. A reply that already carries a control marker ends
            // the turn explicitly and is left alone, as is a suspended plan.
            if !goal_suspended
                && !plan_open
                && failure_nudges < FAILURE_LOOP_MAX_NUDGES
                && !last_round_failures.is_empty()
                && !has_trailing_control_marker(&sr.content)
                && !turn_cancelled.load(Ordering::SeqCst)
            {
                failure_nudges += 1;
                if !sr.content.is_empty() {
                    let mut assistant_msg = json!({
                        "role": "assistant",
                        "content": sr.content,
                    });
                    if !sr.reasoning_content.is_empty() {
                        assistant_msg["reasoning_content"] = json!(sr.reasoning_content);
                    }
                    all_messages.push(assistant_msg);
                }
                all_messages.push(json!({
                    "role": "user",
                    "content": failed_round_nudge(&last_round_failures),
                }));
                turn.emit_token(format!(
                    "\n\n[System] The last tool round failed and no todo plan is open (continuation {failure_nudges}/{FAILURE_LOOP_MAX_NUDGES}) — continuing.\n\n"
                ));
                log_event(
                    &state,
                    "INFO",
                    format!(
                        "failure loop: final answer after a failed tool round, continuing: session_id={}, nudge={failure_nudges}, failed={}",
                        session_id,
                        last_round_failures.len()
                    ),
                );
                continue;
            }

            // ── Deliverable reminder ────────────────────────────────────────
            // A turn that wrote files under `.data/tmp` but never a project
            // file is the "report left in the swept area" failure. Remind once;
            // if the temp files were purely intermediate, the model just
            // finishes and the turn ends. The rule itself is `SCRATCH_RULE`, so
            // this nudge cannot describe the sweep differently than the note
            // the write already returned.
            if !goal_suspended
                && !deliverable_hinted
                && crate::tools::turn_needs_deliverable_reminder(&session_id)
            {
                deliverable_hinted = true;
                all_messages.push(json!({
                    "role": "user",
                    "content": format!(
                        "{CONTEXT_DELIVERABLE_MARKER}\nThis turn wrote files under `.data/tmp` but never one in a project folder. {} If the temp files were only intermediate, just finish your answer.\n",
                        crate::tools::SCRATCH_RULE
                    ),
                }));
                turn.emit_token(
                    "\n\n[System] Deliverable reminder: files directly in `.data/tmp` are swept — copy anything the user should keep into a project folder.\n\n".to_string(),
                );
                continue;
            }

            // Control markers are signals, not answer text. A reply that held
            // nothing but `[goal:DONE]` — the model declaring itself finished —
            // stripped down to nothing and closed the turn on an empty bubble:
            // the transcript looked like the model never answered at all.
            // Judge emptiness on what the user would actually see.
            let final_text = strip_control_markers(&sr.content);

            // Defensive: `stream_chat_request` already rejects an empty
            // completion, so this is only reachable if that check is ever lost
            // again. Never close the transcript on nothing — the user would be
            // left with the previous partial text and a task that stopped
            // mid-way. Surface it as a failure the retry button can act on.
            if final_text.trim().is_empty() {
                let err =
                    "the model returned an empty reply, so the turn stopped before producing an answer"
                        .to_string();
                log_event(
                    &state,
                    "WARN",
                    format!(
                        "empty final answer, ending the turn: session_id={session_id}, content_chars={}",
                        sr.content.chars().count()
                    ),
                );
                turn.emit_error(&err);
                return Err(err);
            }

            goal_done_marker = trailing_goal_marker(&sr.content);
            final_answer = Some(final_text);
            break;
        }

        let assistant_tcs: Vec<Value> = sr
            .tool_calls
            .iter()
            .map(|(id, name, args)| {
                json!({
                    "id": id,
                    "type": "function",
                    "function": { "name": name, "arguments": args }
                })
            })
            .collect();
        // The round's narration and its thinking ride along with the calls (see
        // `assistant_tool_message`): dropping them lost the line the model had
        // just told the user.
        all_messages.push(assistant_tool_message(
            &sr.content,
            &sr.reasoning_content,
            assistant_tcs,
        ));

        // ── Plan the round ───────────────────────────────────────────────────
        // A round can carry several calls. Every one of them is answered, but
        // two gates can keep it from running: the tool was disabled earlier in
        // this session (its consecutive-failure budget is spent), or the turn's
        // tool-call budget is spent. Both are settled here — in `tool_calls`
        // order, before anything is dispatched — so the request that follows
        // still carries one `tool` message per `tool_call_id`.
        //
        // Batching changes one thing about the guard: a call that trips the
        // limit no longer stops the calls beside it, because those are already
        // running. The verdict applies from the next round on.
        turn.set_phase("tools");
        // Where this round's steps start in the trace, so the per-step memory
        // lookup below reads exactly the tools this round ran.
        let steps_before = trace.steps.len();
        run_tool_round(
            ToolRound {
                app: &app,
                state: state.inner(),
                config: &config,
                session_id: &session_id,
                skill_evolution_root: skill_evolution_root.as_deref(),
                subagents_enabled,
                mcp_tool_map: &mcp_tool_map,
                enabled_agents: &enabled_agents,
                turn_cancelled: &turn_cancelled,
                activated_skills: &activated_skills,
                workspace_dir_for_roots: &workspace_dir_for_roots,
                loaded_this_turn: &mut loaded_this_turn,
                active_skill_dirs: &mut active_skill_dirs,
                turn: &turn,
                guard,
                failure_limit,
                memory_tool_called: &mut memory_tool_called,
                budget_stop: &mut budget_stop,
                timer_armed: &mut timer_armed_this_turn,
                trace: &mut trace,
            },
            &sr,
            &mut all_messages,
        )
        .await;

        // What this round left failed, for the failed-round nudge below: one
        // `(tool, failure line)` per failed step. Background-routed and
        // blocked calls leave no trace step, so they are not here — their
        // placeholder / notice already told the model what to do.
        last_round_failures = trace.steps[steps_before..]
            .iter()
            .filter(|step| !step.ok)
            .map(|step| (step.tool.clone(), step.summary.clone()))
            .collect();

        // ── Per-step memory recall ───────────────────────────────────────────
        // The turn-start hint is frozen into the newest user message, which
        // sits inside the cached prefix: in a long tool loop that message never
        // changes, so the memories matching what the agent is doing *now* — the
        // tool that just ran, the error it just got, the goal still open — were
        // never looked up. Ask again here, on this step's own state, and let
        // the answer ride at the very tail of the next request.
        step_memory_note = None;
        if memory_hint_enabled
            && round_hint_triggers < crate::tools::memory::MAX_ROUND_HINT_TRIGGERS
            && round_hint_keys_added < crate::tools::memory::MAX_ROUND_HINT_KEYS
        {
            let mut parts: Vec<String> = Vec::new();
            for step in &trace.steps[steps_before..] {
                // Only failed steps carry actionable error text; a passing
                // generic tool name (`run_shell`, `file_actions`) would keep
                // pulling unrelated entries out of the corpus.
                if !step.ok {
                    parts.push(step.tool.clone());
                    if !step.summary.is_empty() {
                        parts.push(step.summary.clone());
                    }
                }
            }
            let unresolved = crate::tools::todos::unresolved_titles(
                &trace_workspace_dir,
                &session_id,
                3,
            );
            parts.extend(unresolved);
            let step_query = parts.join(" ");
            if !parts.is_empty() && step_query != last_round_hint_query {
                last_round_hint_query = step_query.clone();
                if let Some(hint) = crate::tools::memory::build_round_memory_hint(
                    &trace_workspace_dir,
                    &step_query,
                    &trace.injected,
                    config.self_evolution_mode,
                ) {
                    round_hint_triggers += 1;
                    round_hint_keys_added += hint.keys.len();
                    step_memory_note = Some(hint.text.clone());
                    trace.note_keys(&hint.keys);
                    log_event(
                        &state,
                        "DEBUG",
                        format!(
                            "memory step note queued: session_id={session_id} chars={} keys={}",
                            hint.text.chars().count(),
                            hint.keys.join(",")
                        ),
                    );
                }
            }
        }
    }

    trace.finish(if final_answer.is_some() {
        "completed"
    } else {
        "incomplete"
    });
    // ── Review queue ─────────────────────────────────────────────────────────
    // A turn that failed somewhere, or one that closed by declaring the goal
    // done, is queued for the next maintenance pass: its inventory reads the
    // queue first, so the freshest evidence is looked at without hunting the
    // trace window.
    if trace.enabled && (trace.failed() || goal_done_marker) {
        let failed_steps = trace.steps.iter().filter(|step| !step.ok).count();
        crate::tools::memory::enqueue_review(
            &trace_workspace_dir,
            &crate::tools::memory::ReviewItem {
                session_id: trace.session_id.clone(),
                turn_id: trace.turn_id.clone(),
                queued_at: chrono::Utc::now().to_rfc3339(),
                reason: if trace.failed() { "failed" } else { "goal_done" }.to_string(),
                failed_steps,
                injected: trace.injected.clone(),
                user_text: trace.user_text.clone(),
            },
        );
    }
    // The entries the turn was shown get one more hit (and one more failed hit
    // when the turn failed somewhere) — cumulative in their front matter, so
    // the signal outlives the trace window.
    if trace.enabled {
        crate::tools::memory::record_trace_usage(
            &trace_workspace_dir,
            &trace.injected,
            trace.failed(),
        );
    }
    record_turn_conclusion(
        &app,
        &state,
        &config,
        &session_id,
        final_answer,
        memory_tool_called,
    );
    log_event(
        &state,
        "INFO",
        format!("chat_completion finished: session_id={}", session_id),
    );
    // `emit_done` closes the inbox before announcing the end; the InboxGuard
    // covers the error path, where `chat-done` is never emitted.
    turn.emit_done();
    Ok(())
}

/// `use_skill` of the main agent: loads one skill for this turn.
///
/// It is a barrier in the tool loop, not a concurrent call, because it mutates
/// the round's own state: the active skill directories, the "loaded this turn"
/// set and the skill-context message that is appended after the round's `tool`
/// messages.
///
/// Returns the tool result and, when the skill was newly loaded, the context
/// message for the model.
#[allow(clippy::too_many_arguments)]
fn load_skill_for_call(
    app: &AppHandle,
    session_id: &str,
    workspace_root: &Path,
    call_id: &str,
    args: &Value,
    activated_skills: &[String],
    loaded_this_turn: &mut std::collections::HashSet<String>,
    active_skill_dirs: &mut Vec<(String, PathBuf)>,
) -> (String, Option<Value>) {
    let skill_name = args["skill_name"].as_str().unwrap_or("");
    let ws_skills_dir = crate::workspace::skills_root(workspace_root);

    let Ok(resolved_skill) = skills::resolve_skill_by_name(&ws_skills_dir, skill_name) else {
        return (format!("Error: Skill '{}' not found.", skill_name), None);
    };
    let skill = resolved_skill.skill;
    let dyn_marker = format!("--- Skill (Dynamically Loaded): {} ---", skill.name);

    // Explicit "already loaded" state: recorded by earlier turns
    // (`loaded_skills` on the message history) or loaded earlier in this same
    // turn.
    if activated_skills.contains(&skill.name) || loaded_this_turn.contains(&skill.name) {
        return (format!("Skill '{}' already loaded.", skill_name), None);
    }

    loaded_this_turn.insert(skill.name.clone());
    // Track skill dir for skill_read tool injection
    if !active_skill_dirs.iter().any(|(n, _)| n == &skill.name) {
        active_skill_dirs.push((skill.name.clone(), resolved_skill.skill_dir.clone()));
    }
    let cmd_constraint = if skill.allowed_commands.is_empty() {
        String::new()
    } else {
        format!(
            "\n[Preferred commands for this skill: {}]\n",
            skill.allowed_commands.join(", ")
        )
    };
    let skill_context = format!(
        "INTERNAL CONTEXT - DYNAMICALLY LOADED SKILL (not a user request):\n\
{}\n[Skill root: {}]\n[Skill file: {}]\n{}{}",
        dyn_marker,
        resolved_skill.skill_dir.display(),
        resolved_skill.skill_file.display(),
        cmd_constraint,
        skill.system_prompt
    );
    // Structured state event: the UI records this on the assistant message and
    // sends it back as `loaded_skills` on the next turn, so a skill is loaded
    // at most once per session. `session_id` routes the event: a
    // winding-down turn must not record its skill inside another chat.
    // `call_id` ties the row to this call, so a parallel round can settle it
    // without touching the other running tools.
    crate::events::emit(
        &app,
        crate::events::SKILL_LOADED,
        crate::events::SkillLoaded {
            session_id: session_id.to_string(),
            call_id: call_id.to_string(),
            skill_name: skill.name.clone(),
        },
    );

    (
        format!(
            "Skill '{}' loaded. Follow its instructions to fulfill the request.",
            skill_name
        ),
        Some(json!({ "role": "user", "content": skill_context })),
    )
}
