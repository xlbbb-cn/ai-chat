//! Which tool calls of one assistant round may run concurrently.
//!
//! A round is the list of `tool_calls` the model emitted in one response. Most
//! of them are independent reads — file reads, searches, builds, MCP queries —
//! but a few mutate state the *round* shares: `use_skill` grows the allowed
//! command list and the skill directories the rest of the round is executed
//! against, and `file_actions` write/patch/delete rewrite a file another call
//! in the same round may be reading. Those run alone, in `tool_calls` order,
//! and split the round into segments.
//!
//! Classification is deliberately an allowlist: a tool nobody thought about
//! here (or a future one) is a barrier, which is exactly the sequential
//! behaviour that existed before batching. Silence is safe.

use serde_json::Value;

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};

/// How one tool call is scheduled inside its round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallMode {
    /// Runs alone, in `tool_calls` order, and splits the concurrent segments
    /// on both sides of it.
    Barrier,
    /// May run together with the concurrent calls next to it.
    Concurrent,
}

/// `file_actions` actions that only read the workspace. Every other action of
/// that tool (`write`, `patch`, `rename`, `move`, `mkdir`, `delete`) rewrites
/// state a sibling call could be reading, so those are barriers. Plan mode
/// reuses the same list as its read-only allowlist (`crate::plan`).
pub(crate) const READ_ONLY_FILE_ACTIONS: &[&str] = &["read", "list", "search", "diff"];

/// Whether `name` may share its segment with a neighbouring call.
///
/// `is_mcp` is decided by the caller: MCP tool names are generated per server
/// (`mcp_<hash>_<tool>`) and are not in this match at all. They are safe to
/// interleave because a stdio server serialises its own pool and the HTTP
/// transports open one connection per call.
pub(crate) fn call_mode(name: &str, args: &Value, is_mcp: bool) -> CallMode {
    if is_mcp {
        return CallMode::Concurrent;
    }
    match name {
        // A `direct` script is one process per call; the runner awaits the
        // child, so two of them overlap instead of queueing. The shell working
        // directory is the caller's, and two commands that fight over it are
        // the model's choice, not a race this module can resolve.
        //
        // `serve` is different: `start` registers a process the *next* call of
        // the round depends on (`stop` by the id it returned, a `direct` curl
        // to the port it listens on), and `stop`/`list` mutate the registry.
        // Run concurrently, `serve start` + `stop` raced each other and the
        // stop could land first. All three serve actions are barriers.
        "run_shell" => {
            let run_type = args["run_type"].as_str().unwrap_or("direct");
            if run_type.trim().eq_ignore_ascii_case("serve") {
                CallMode::Barrier
            } else {
                CallMode::Concurrent
            }
        }
        "file_actions" => {
            let action = args["action"].as_str().unwrap_or("");
            if READ_ONLY_FILE_ACTIONS.contains(&action) {
                CallMode::Concurrent
            } else {
                CallMode::Barrier
            }
        }
        // Read-only within one skill directory.
        "skill_read" => CallMode::Concurrent,
        // Pure computation with no shared state at all.
        "calculator" => CallMode::Concurrent,
        // A delegation owns its own mission, MCP session and deliverable
        // directory; two delegations in one round are independent.
        "call_subagent" => CallMode::Concurrent,
        // Everything else mutates round state (`use_skill`), a per-session
        // file another call may read-modify-write (`memory`, `todos`), the
        // timer registry, the mission database or the tool registry
        // (`background_task`, `mcp_self`, `skill_merge`).
        _ => CallMode::Barrier,
    }
}

/// Splits a round into the segments it is executed in, as half-open index
/// ranges. A barrier is always a one-element range, so the caller can execute
/// every range in order: a range of one runs alone, a longer range may run its
/// calls concurrently.
pub(crate) fn plan_segments(modes: &[CallMode]) -> Vec<std::ops::Range<usize>> {
    let mut segments = Vec::new();
    let mut start = 0;
    while start < modes.len() {
        if modes[start] == CallMode::Barrier {
            segments.push(start..start + 1);
            start += 1;
            continue;
        }
        let mut end = start;
        while end < modes.len() && modes[end] == CallMode::Concurrent {
            end += 1;
        }
        segments.push(start..end);
        start = end;
    }
    segments
}

/// Runs the calls of one segment: at most `max_parallel` at a time, each result
/// returned with the index of the call that produced it.
///
/// Two things this does that `chunks(max_parallel)` + `join_all` did not:
///
/// - **A freed slot starts the next call at once.** Batching waited for the
///   slowest call of a batch before opening the next one, so one 60 s call held
///   back every call behind it while the other slots sat idle.
/// - **Stop is read at the moment a call would start**, not between batches:
///   the source is only pulled when a slot frees, and the flag is read on that
///   pull. Calls already in flight finish (they started before the click) and
///   are returned; the rest never start and do not appear in the output — the
///   caller's `None` slot is what tells "cancelled before it ran" from "ran".
///
/// `run_one` returns a boxed future because a call borrows the caller's state
/// (`&planned[i]`, `&AppState`, the turn, …), and a plain `Fn(usize) -> Fut`
/// cannot express a future that borrows from the closure's captures.
pub(crate) async fn run_round<'f, T, F>(
    runnable: &[usize],
    max_parallel: usize,
    cancelled: &AtomicBool,
    run_one: F,
) -> Vec<(usize, T)>
where
    // `Send` because the whole turn runs on a spawned task: a call's future
    // carries the turn's state across await points.
    F: Fn(usize) -> Pin<Box<dyn Future<Output = T> + Send + 'f>>,
{
    use futures_util::stream::{self, StreamExt};

    let mut finished = Vec::with_capacity(runnable.len());
    let mut stream = stream::iter(runnable.iter().copied())
        .take_while(|_| std::future::ready(!cancelled.load(Ordering::SeqCst)))
        .map(|index| {
            // Borrow the closure, never move it: the map closure is called
            // once per call and has to stay callable.
            let run_one = &run_one;
            async move { (index, run_one(index).await) }
        })
        .buffer_unordered(max_parallel.max(1));
    while let Some(item) = stream.next().await {
        finished.push(item);
    }
    finished
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mode(name: &str, args: Value) -> CallMode {
        call_mode(name, &args, false)
    }

    #[test]
    fn reads_search_and_builds_run_concurrently() {
        assert_eq!(
            mode("file_actions", json!({"action": "read"})),
            CallMode::Concurrent
        );
        assert_eq!(
            mode("file_actions", json!({"action": "search"})),
            CallMode::Concurrent
        );
        assert_eq!(mode("run_shell", json!({})), CallMode::Concurrent);
        assert_eq!(mode("skill_read", json!({})), CallMode::Concurrent);
        assert_eq!(mode("calculator", json!({})), CallMode::Concurrent);
        assert_eq!(mode("call_subagent", json!({})), CallMode::Concurrent);
    }

    /// `run_shell` is classified by what it does, not by its name: a `direct`
    /// script overlaps with its neighbours, `serve` start/stop/list mutate the
    /// registry the round shares and are barriers.
    #[test]
    fn run_shell_serve_actions_are_barriers() {
        assert_eq!(
            mode("run_shell", json!({"run_type": "direct"})),
            CallMode::Concurrent
        );
        for action in ["start", "stop", "list"] {
            assert_eq!(
                mode(
                    "run_shell",
                    json!({"run_type": "serve", "action": action})
                ),
                CallMode::Barrier,
                "serve {action} must not run next to a sibling"
            );
        }
        // `run_type` defaults to `direct`; a stray `action` alone (which the
        // tool rejects) must not accidentally look concurrent.
        assert_eq!(
            mode("run_shell", json!({"run_type": "Serve"})),
            CallMode::Barrier
        );
    }

    #[test]
    fn mutations_and_round_state_are_barriers() {
        for action in ["write", "patch", "rename", "move", "mkdir", "delete"] {
            assert_eq!(
                mode("file_actions", json!({"action": action})),
                CallMode::Barrier,
                "file_actions {action} must not run next to a sibling"
            );
        }
        for name in [
            "use_skill",
            "memory",
            "todos",
            "timer_set",
            "timer_list",
            "timer_cancel",
            "background_task",
            "mcp_self",
            "skill_merge",
            "add_task",
            "update_task_status",
            "get_active_tasks",
            "mark_mission_accomplished",
        ] {
            assert_eq!(mode(name, json!({})), CallMode::Barrier, "{name}");
        }
        // An unknown tool is a barrier: silence must stay sequential.
        assert_eq!(mode("some_future_tool", json!({})), CallMode::Barrier);
    }

    #[test]
    fn mcp_tools_are_concurrent() {
        assert_eq!(
            call_mode("mcp_deadbeef_search", &json!({}), true),
            CallMode::Concurrent
        );
        // The same name without the MCP map entry is unknown, hence a barrier.
        assert_eq!(
            call_mode("mcp_deadbeef_search", &json!({}), false),
            CallMode::Barrier
        );
    }

    #[test]
    fn segments_split_on_barriers() {
        use CallMode::{Barrier, Concurrent};
        assert_eq!(
            plan_segments(&[Concurrent, Concurrent, Barrier, Concurrent]),
            vec![0..2, 2..3, 3..4]
        );
        assert_eq!(
            plan_segments(&[Barrier, Concurrent, Concurrent, Barrier, Barrier]),
            vec![0..1, 1..3, 3..4, 4..5]
        );
        assert_eq!(plan_segments(&[Barrier]), vec![0..1]);
        assert!(plan_segments(&[]).is_empty());
    }

    /// A freed slot starts the next call at once: with batches of three, the
    /// three calls behind a slow one could not even begin until it finished.
    #[tokio::test]
    async fn a_round_keeps_the_pool_full() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;
        use std::time::Duration;

        let cancelled = AtomicBool::new(false);
        let in_flight = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let order = Arc::new(std::sync::Mutex::new(Vec::new()));
        let runnable: Vec<usize> = (0..6).collect();

        let finished = run_round(&runnable, 3, &cancelled, |index| {
            let in_flight = in_flight.clone();
            let peak = peak.clone();
            let order = order.clone();
            Box::pin(async move {
                let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                // Call 0 is the slow one.
                let delay = if index == 0 { 60 } else { 1 };
                tokio::time::sleep(Duration::from_millis(delay)).await;
                in_flight.fetch_sub(1, Ordering::SeqCst);
                order.lock().unwrap().push(index);
                index * 10
            })
        })
        .await;

        assert_eq!(finished.len(), 6, "every call ran");
        assert_eq!(
            peak.load(Ordering::SeqCst),
            3,
            "the pool stays at max_parallel, no more"
        );
        let order = order.lock().unwrap().clone();
        let slow_at = order.iter().position(|&i| i == 0).unwrap();
        assert!(
            slow_at >= 3,
            "the fast calls behind the slow one must not wait for it: {order:?}"
        );
        let mut indexes: Vec<usize> = finished.iter().map(|(index, _)| *index).collect();
        indexes.sort_unstable();
        assert_eq!(indexes, vec![0, 1, 2, 3, 4, 5]);
        for (index, value) in finished {
            assert_eq!(value, index * 10, "a result keeps the index of its call");
        }
    }

    /// Stop is read when the next call would start: what is already in flight
    /// finishes and is returned, nothing new starts.
    #[tokio::test]
    async fn a_stopped_round_starts_no_more_calls() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;

        let cancelled = Arc::new(AtomicBool::new(false));
        let ran = Arc::new(AtomicUsize::new(0));
        let runnable: Vec<usize> = (0..6).collect();
        let flag = cancelled.clone();
        let counter = ran.clone();

        let finished = run_round(&runnable, 2, &cancelled, move |index| {
            let flag = flag.clone();
            let counter = counter.clone();
            Box::pin(async move {
                counter.fetch_add(1, Ordering::SeqCst);
                // The first call is the one the user stopped while it ran.
                flag.store(true, Ordering::SeqCst);
                index
            })
        })
        .await;

        assert!(
            finished.len() <= 2,
            "no call starts after the stop: {finished:?}"
        );
        assert!(!finished.is_empty(), "the calls in flight still report");
        assert_eq!(ran.load(Ordering::SeqCst), finished.len());
    }

    /// `max_parallel` 1 is the old sequential behaviour: one at a time, in the
    /// order the model emitted them.
    #[tokio::test]
    async fn one_at_a_time_runs_in_order() {
        let cancelled = AtomicBool::new(false);
        let runnable: Vec<usize> = (0..4).collect();
        let finished = run_round(&runnable, 1, &cancelled, |index| {
            Box::pin(async move { index })
        })
        .await;
        assert_eq!(finished, vec![(0, 0), (1, 1), (2, 2), (3, 3)]);
    }
}
