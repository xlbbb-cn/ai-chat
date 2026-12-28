// Extracted from `lib.rs`. Kept reachable as `crate::<Name>` through the
// re-exports in `lib.rs`, so no caller changed.
use crate::config::AppConfig;
use crate::logger::AppLogger;
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use tauri::AppHandle;
/// The payload stays until the wait ends, so a webview reload can restore the
/// gate (`get_pending_confirm`) instead of leaving the turn blocked on an
/// invisible dialog until the timeout.
/// A pending approval: what the UI shows and how the answer travels back.
pub struct ConfirmPending {
    pub request_id: String,
    /// The conversation whose turn is blocked. The gate is routed by it, and a
    /// stale answer can only ever consume its own request.
    pub session_id: String,
    pub payload: serde_json::Value,
    pub tx: tokio::sync::oneshot::Sender<ToolConfirmation>,
}

/// Serialized user decisions: tool confirmation, the `todos ask` form and
/// external-agent approval. Every slot holds one sender, so a second request
/// queues on the gate instead of overwriting the pending dialog.
///
/// The gates are keyed by conversation and shared by all three kinds. They used
/// to be app-wide, which meant a background turn's approval queued behind the
/// dialog the user was looking at; its timeout then read as "the user said no",
/// and nothing on screen ever said so. They were also one lock per *kind*, so a
/// question form and an approval card could be open in the same conversation at
/// once — the transcript renders one gate per conversation, so one of the two
/// was invisible until its ceiling. A conversation asks one thing at a time,
/// whatever the kind; two conversations never wait for each other.
pub struct ConfirmState {
    /// One-shot channel sender used to relay the user's confirm/deny response
    /// back to a waiting `execute_tool` call, keyed by conversation. Stores the
    /// request_id alongside the sender so a stale confirmation can never
    /// approve the wrong command.
    pub sender: Mutex<std::collections::HashMap<String, ConfirmPending>>,
    /// The gate lock of each conversation (see [`ConfirmState::gate`]).
    gates: tokio::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Pending `todos ask` form: the payload the UI shows (kept so a webview
    /// reload can restore the panel via `get_pending_todo_ask`) plus the
    /// one-shot sender that carries the user's answers back to the blocked
    /// tool call. Addressed by `request_id`, keyed by conversation.
    pub todo_ask: Mutex<std::collections::HashMap<String, TodoAskPending>>,
    /// External-agent ids (`cli` / `cloud`) the user already approved in this
    /// app run. Each such agent asks once, then runs without prompting until
    /// restart — unless its `require_approval` switch is off.
    pub external_confirmed: Mutex<std::collections::HashSet<String>>,
}

impl ConfirmState {
    /// The single gate of one conversation: an approval card, a `todos ask`
    /// form and an external-agent approval all queue here.
    ///
    /// The queue *is* the point — the transcript shows one gate per
    /// conversation, so two open at once would hide one of them. Another
    /// conversation never waits for it.
    pub async fn gate(&self, session_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        per_conversation(&self.gates, session_id).await
    }
}

impl Default for ConfirmState {
    fn default() -> Self {
        Self {
            sender: Mutex::new(std::collections::HashMap::new()),
            gates: tokio::sync::Mutex::new(std::collections::HashMap::new()),
            todo_ask: Mutex::new(std::collections::HashMap::new()),
            external_confirmed: Mutex::new(std::collections::HashSet::new()),
        }
    }
}

/// Get (or create) the gate lock of one conversation, pruning the ones nothing
/// holds any more.
async fn per_conversation(
    map: &tokio::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    session_id: &str,
) -> Arc<tokio::sync::Mutex<()>> {
    let mut map = map.lock().await;
    // A lock only the map references belongs to a conversation with no dialog
    // open: dropping it keeps the map from growing with every chat this run
    // ever ran a tool in.
    if map.len() > 32 {
        map.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    Arc::clone(map.entry(session_id.to_string()).or_default())
}

pub struct AppState {
    pub config: Mutex<AppConfig>,
    pub config_path: PathBuf,
    /// Which window this is — primary (owns the shared config) or a shadow
    /// running on a private copy (see `instance.rs`).
    pub instance: crate::instance::Instance,
    pub workspace_dir: Mutex<PathBuf>,
    pub mcp_servers_path: PathBuf,
    pub agents_config_path: PathBuf,
    pub db: Mutex<Connection>,
    pub logger: Mutex<AppLogger>,
    /// The running [`crate::turn::LlmTurn`] bases, keyed by session id. Several
    /// conversations can run a turn at once (new chat while a reply streams);
    /// a new turn in the SAME session supersedes the old one — its flag is set
    /// permanently, so a superseded turn keeps polling its own dead flag and
    /// can never be resurrected. Stop pressed while idle cannot leak into the
    /// next turn either: the next turn installs its own flag.
    pub turns: crate::turn::TurnRegistry,
    /// Cancellation slot of the silent evolution-maintenance turn (the
    /// empty-state "nap face"). `Some(flag)` while a pass is running; a new
    /// pass is refused until it clears. Separate from the chat turn registry
    /// on purpose: the maintenance turn must never share a cancel flag or the
    /// `chat-*` event stream with a real chat turn.
    pub evolution_maintenance: Mutex<Option<Arc<AtomicBool>>>,
    /// Monotonic id for the injection window of every chat turn.
    pub turn_seq: AtomicU64,
    /// Everything that blocks on a user decision: tool confirmation, the
    /// `todos ask` form and external-agent approval. Grouped because they share
    /// one rule — at most one dialog at a time — and must not be scattered
    /// across the rest of the application state.
    pub confirm: ConfirmState,
    /// Per-server diagnostic log buffer (in-memory ring buffer, last
    /// `MAX_MCP_LOG_ENTRIES` entries per server). Populated by mcp.rs at
    /// every save / test / tool call so the UI can show what happened.
    pub mcp_logs: std::sync::Arc<
        Mutex<
            std::collections::HashMap<String, std::collections::VecDeque<crate::mcp::McpLogEntry>>,
        >,
    >,
    /// Server IDs whose current test has been cancelled by the user.
    pub mcp_cancelled_tests: std::sync::Arc<Mutex<std::collections::HashSet<String>>>,
    /// Prompt cost of each enabled server's tool schemas, as of the last turn
    /// that built the tool list (server id → `McpSchemaCost`). Filled by
    /// `build_turn_tools` — the one place every enabled server's tools are
    /// listed — and read by the MCP panel (`get_mcp_schema_costs`). Empty
    /// until a turn has run.
    pub mcp_schema_costs: std::sync::Arc<
        Mutex<std::collections::HashMap<String, crate::mcp::McpSchemaCost>>,
    >,
    /// Cross-turn cache of each MCP server's converted `tools/list`
    /// (server id → converted tools). Validated live once — at app startup by
    /// `mcp::warm_tool_cache`, or on the first use after the entry's
    /// fingerprint or `mcp_revision` changed — and read by every later turn
    /// without a network handshake or a stdio spawn. See `mcp/cache.rs`.
    pub mcp_tool_cache: crate::mcp::McpToolCache,
    /// Live stdio MCP child processes, keyed by server id. Held as a Tokio
    /// mutex so async tasks can lock across await points.
    ///
    /// Each process has its own lock inside the map, so a request to one
    /// server does not hold the map (or another server's process) while it
    /// waits on the pipe.
    pub mcp_children: std::sync::Arc<
        tokio::sync::Mutex<
            std::collections::HashMap<
                String,
                std::sync::Arc<tokio::sync::Mutex<crate::mcp::StdioProcessHandle>>,
            >,
        >,
    >,
    /// Monotonic revision of the MCP registry (`mcp_servers.json`).
    ///
    /// Bumped by every entry change (`save_mcp_server`, `delete_mcp_server`,
    /// `crate::mcp::upsert_server` / `remove_server`). `chat_completion` captures it
    /// when it assembles the tool payload and rebuilds that payload at the next
    /// request boundary when it changed — that is what makes a server created
    /// and enabled by the `mcp_self` tool usable inside the *same* turn.
    pub mcp_revision: AtomicU64,
    /// Long-lived background children started by `run_shell run_type="serve"`.
    /// Killed on demand by the tool and automatically at app exit.
    pub serve_processes: crate::tools::serve::ServeRegistry,
    /// Plugin system: the message bus, the per-plugin instance pools and the
    /// per-plugin log / event rings. Workspace-scoped: a switch stops every
    /// instance and the next call re-spawns it rooted in the new tree.
    pub plugins: crate::plugins::PluginHost,
    /// Cross-conversation file race protection for `file_actions`: per-path
    /// write locks plus stale-write detection (another conversation modified
    /// a file after this session last read it → the write is refused with a
    /// re-read instruction). In-memory, cleared on restart.
    pub file_locks: crate::tools::file_locks::FileLockRegistry,
    /// Shared cross-session activity feed: which conversation holds which
    /// path right now, what was touched recently, and a bounded ring of write
    /// events. The `file_actions` guard feeds it, the `session_activity` tool
    /// and the History panel read it. In-memory, cleared on restart.
    pub session_activity: std::sync::Arc<crate::tools::session_activity::SessionActivityRegistry>,
    /// Turn-scoped background tool tasks (`run_in_background: true`). Their
    /// finished results are injected into the conversation at the next request
    /// boundary; the whole session is torn down when the turn ends.
    pub background_tasks: crate::tools::background::BackgroundRegistry,
    /// Session-scoped memories: session_id -> key -> JSON entry.
    pub session_memories: Mutex<
        std::collections::HashMap<String, std::collections::HashMap<String, serde_json::Value>>,
    >,
    /// Block-level fingerprint of the last request each session sent — the
    /// baseline `api_requests.prefix_break` compares a round against (see
    /// `llm_complete::PromptShape`). Value is `(model, shape)`. In-memory and
    /// bounded to a few sessions; after a restart the next round reads `cold`.
    pub prompt_shapes:
        Mutex<std::collections::HashMap<String, (String, crate::llm_complete::PromptShape)>>,
    /// Tools disabled for the rest of a chat session after repeated failures
    /// (Settings → Advanced). Shared by the main agent, its helper and every
    /// sub-agent of the session; in-memory only, cleared when the limit is
    /// reconfigured or the app exits.
    pub tool_guard: crate::turn::guard::ToolFailureGuard,
    /// Where the launch-time database pass stands (see `crate::db::startup_maintenance`).
    /// The boot veil waits on it: `get_startup_maintenance_state` reads this,
    /// the `startup-maintenance` event follows it, and because the pass claims
    /// `checking` synchronously in `setup`, a webview that loads mid-pass is
    /// never told "idle". In-memory only — it describes *this* launch.
    pub startup_maintenance: Mutex<crate::db::MaintenanceState>,
}

impl AppState {
    /// Hidden workspace state root (`<workspace>/.data`).
    pub fn data_dir(&self) -> PathBuf {
        crate::workspace::data_root(&crate::util::lock_recover(&self.workspace_dir))
    }

    /// Active workspace SQLite database (`<workspace>/.data/chat.db`).
    pub fn db_path(&self) -> PathBuf {
        crate::workspace::db_path(&crate::util::lock_recover(&self.workspace_dir))
    }

    /// Active workspace skill status file (`<workspace>/.data/skills.status`).
    pub fn skills_status_path(&self) -> PathBuf {
        crate::workspace::skills_status_path(&crate::util::lock_recover(&self.workspace_dir))
    }

    /// Current MCP registry revision (see `AppState::mcp_revision`).
    pub fn mcp_revision(&self) -> u64 {
        self.mcp_revision.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Mark the MCP registry as changed, so an in-flight turn rebuilds its MCP
    /// tool segment at the next request boundary.
    pub fn bump_mcp_revision(&self) -> u64 {
        self.mcp_revision
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1
    }

    /// Construct and publish the [`crate::turn::LlmTurn`] base for a new chat turn:
    /// mints the monotonic window id, freezes the configuration into the base
    /// and enforces the concurrency limit (a superseding turn of the same
    /// session does not count as a new slot). The injection inbox is owned by
    /// the base, so a previous turn's undelivered items can never be drained
    /// by this one.
    ///
    /// The refusal is typed ([`crate::turn::StartRefused`]): an admission refusal is
    /// transient and the caller retries, which wire text alone could not say.
    pub fn begin_turn(
        &self,
        app: AppHandle,
        session_id: &str,
        turn_id: &str,
        model: &str,
        config: AppConfig,
    ) -> Result<Arc<crate::turn::LlmTurn>, crate::turn::StartRefused> {
        let (spec, max_concurrent) = self.turn_spec(app, session_id, turn_id, model, config);
        let base = self.turns.begin(spec, max_concurrent)?;
        self.note_open_turn(session_id, turn_id, model);
        Ok(base)
    }

    /// The [`crate::turn::TurnSpec`] for a new base, plus the admission limit it
    /// is published under.
    ///
    /// The three entry points differ only in the takeover rule they publish
    /// with; minting the window id and reading the limit out of the frozen
    /// configuration is the same three lines in each, and a window id minted
    /// twice — or a limit read after the config has moved into the spec — is
    /// exactly the slip this keeps in one place.
    fn turn_spec<'a>(
        &self,
        app: AppHandle,
        session_id: &'a str,
        turn_id: &'a str,
        model: &'a str,
        config: AppConfig,
    ) -> (crate::turn::TurnSpec<'a>, u32) {
        let max_concurrent = config.max_concurrent_turns;
        let spec = crate::turn::TurnSpec {
            app,
            session_id,
            window_id: self
                .turn_seq
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst),
            turn_id,
            model,
            config,
        };
        (spec, max_concurrent)
    }

    /// Record a published turn in the on-disk ledger (`crate::db::open_turns`).
    ///
    /// Best effort by design: the ledger exists so a *later* launch can tell
    /// that the turn never ended, so a failed write costs that record and
    /// nothing else — never the turn the user just started.
    fn note_open_turn(&self, session_id: &str, turn_id: &str, model: &str) {
        // No id, nothing to key on: an old client that never minted one simply
        // goes unrecorded, exactly as before this ledger existed.
        if turn_id.is_empty() {
            return;
        }
        // The guard is dropped before anything logs: the logger and the database
        // are independent locks and this module never nests them.
        let failed = match self.db.lock() {
            Ok(db) => crate::db::open_turn(
                &db,
                turn_id,
                session_id,
                model,
                std::process::id(),
                crate::util::now_ms(),
            )
            .err(),
            // A poisoned connection is the caller's problem to report; the
            // ledger simply does not learn about this turn.
            Err(_) => return,
        };
        if let Some(err) = failed {
            if let Ok(logger) = self.logger.lock() {
                logger.log(
                    "WARN",
                    &format!(
                        "could not record the open turn: session_id={session_id}, error={err}"
                    ),
                );
            }
        }
    }

    /// Forget a turn's ledger row (`crate::db::open_turns`), warning if it cannot.
    ///
    /// Called from the one place a turn is unpublished, so the row and the
    /// registry entry disappear together on every exit path.
    pub(crate) fn close_open_turn(&self, turn_id: &str) {
        if turn_id.is_empty() {
            return;
        }
        let failed = match self.db.lock() {
            Ok(db) => crate::db::close_turn(&db, turn_id)
                .err()
                .map(|err| err.to_string()),
            Err(_) => Some("database lock poisoned".to_string()),
        };
        if let Some(err) = failed {
            if let Ok(logger) = self.logger.lock() {
                logger.log(
                    "WARN",
                    &format!("could not close the open turn: turn_id={turn_id}, error={err}"),
                );
            }
        }
    }

    /// Hand a reserved session back after a failure before the turn started.
    ///
    /// The registry entry and its ledger row go together: a turn that never ran
    /// must not look, to the next launch, like one that was interrupted.
    pub fn release_turn(&self, session_id: &str, turn_id: &str) {
        if self.turns.release(session_id, turn_id) {
            self.close_open_turn(turn_id);
        }
    }

    /// [`Self::begin_turn`] for a caller that must not supersede the user's
    /// turn: the session's existing turn is refused (`session_busy`) instead of
    /// stopped. The IPC bridge uses this so a plugin cannot take a conversation
    /// away from the person typing in it.
    pub fn begin_turn_exclusive(
        &self,
        app: AppHandle,
        session_id: &str,
        turn_id: &str,
        model: &str,
        config: AppConfig,
    ) -> Result<Arc<crate::turn::LlmTurn>, crate::turn::StartRefused> {
        let (spec, max_concurrent) = self.turn_spec(app, session_id, turn_id, model, config);
        let base = self.turns.begin_exclusive(spec, max_concurrent)?;
        self.note_open_turn(session_id, turn_id, model);
        Ok(base)
    }

    /// [`Self::begin_turn`] for the caller that reserved this session with
    /// [`Self::begin_turn_exclusive`]: it replaces **that** reservation, and a
    /// session somebody else took in the meantime is refused (`session_busy`)
    /// instead of stopped.
    ///
    /// The reservation never locked the session — a `begin_turn` from the window
    /// supersedes it legitimately — so "still ours" is decided under the
    /// registry lock inside `adopt`, not by the order of two calls here.
    pub fn adopt_turn(
        &self,
        app: AppHandle,
        session_id: &str,
        turn_id: &str,
        model: &str,
        config: AppConfig,
    ) -> Result<Arc<crate::turn::LlmTurn>, crate::turn::StartRefused> {
        let (spec, max_concurrent) = self.turn_spec(app, session_id, turn_id, model, config);
        let base = self.turns.adopt(spec, max_concurrent)?;
        self.note_open_turn(session_id, turn_id, model);
        Ok(base)
    }
}

/// The answer to an approval gate.
#[derive(Clone, Debug, Default)]
pub struct ToolConfirmation {
    pub confirmed: bool,
    /// The gate closed with **nobody answering**: the prompt hit its ceiling, or
    /// the turn was stopped while it was open. Not a refusal, and it must never
    /// be reported as one — "the user said no" puts a decision in the user's
    /// mouth that they never made, and a goal that reads it ends for no visible
    /// reason. Every caller says which of the two happened.
    pub unanswered: bool,
    pub username: Option<String>,
    pub password: Option<String>,
}

/// A pending `todos ask` form: what the UI shows and how the answers travel
/// back to the blocked tool call. `tx` is consumed by the first reply; the
/// payload stays until the wait ends so a webview reload can restore the
/// panel (`get_pending_todo_ask`).
pub struct TodoAskPending {
    pub request_id: String,
    pub payload: serde_json::Value,
    pub tx: Option<tokio::sync::oneshot::Sender<crate::todos::TodoAskReply>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
        /// A gate belongs to one conversation, and every kind of question shares it.
        ///
        /// The first half is what refused a background turn's tool: approvals were
        /// one app-wide queue, so a card in another chat waited behind the dialog
        /// the user was looking at and its timeout read as "the user said no". The
        /// second half is what hid a question form behind an approval card of the
        /// same chat — the transcript renders one gate per conversation, so two
        /// waiting at once means one of them is invisible until it expires.
    #[tokio::test]
    async fn a_gate_belongs_to_one_conversation() {
        let confirm = ConfirmState::default();

        let a = confirm.gate("chat-a").await;
        assert!(
            Arc::ptr_eq(&a, &confirm.gate("chat-a").await),
            "one conversation keeps one gate, or its own prompts would not queue"
        );
        let b = confirm.gate("chat-b").await;
        assert!(
            !Arc::ptr_eq(&a, &b),
            "two conversations must not share a gate"
        );

        // Holding chat A's gate leaves chat B free to ask…
        let held = Arc::clone(&a).lock_owned().await;
        assert!(
            b.try_lock().is_ok(),
            "another conversation must not wait for the open gate"
        );

        // …while a second prompt of chat A still queues, as it must: one
        // conversation shows one question at a time.
        assert!(
            a.try_lock().is_err(),
            "the same conversation queues on its own gate"
        );
        drop(held);
        assert!(a.try_lock().is_ok(), "the answer releases the gate");
    }
}
