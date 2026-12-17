// App-wide child-process tracking and whole-tree termination.
//
// Long-lived children (stdio MCP servers, `run_shell` serve processes, CLI
// sub-agents) must never outlive the app. Every spawn registers its pid here
// and, on Windows, is assigned to a single job object created with
// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` — so even a hard crash (where Tauri's
// `RunEvent::Exit` never runs) tears the whole tree down when the OS closes
// the app's handles. On Unix, children opt into their own process group and
// the normal exit path kills `-pid`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone)]
struct TrackedEntry {
    #[allow(dead_code)] // diagnostics / future logging
    label: String,
    /// Windows: assigned to the kill-on-close job (so `kill_all` must not also
    /// `taskkill` it by pid — that pid may already belong to another process).
    in_job: bool,
}

/// Pid -> tracking metadata (for logs / diagnostics).
fn registry() -> &'static Mutex<HashMap<u32, TrackedEntry>> {
    static REGISTRY: OnceLock<Mutex<HashMap<u32, TrackedEntry>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// RAII tracking token. Dropping it removes the pid from the registry; the
/// process itself is left alone (callers kill it explicitly or it exits).
pub struct TrackedProcess {
    pid: Option<u32>,
}

impl TrackedProcess {
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }
}

impl Drop for TrackedProcess {
    fn drop(&mut self) {
        if let Some(pid) = self.pid.take() {
            if let Ok(mut registry) = registry().lock() {
                registry.remove(&pid);
            }
        }
    }
}

/// Register a freshly spawned child for app-exit cleanup. The returned token
/// must be kept alive for as long as the child may run.
pub fn track_child(child: &tokio::process::Child, label: impl Into<String>) -> TrackedProcess {
    let pid = child.id();
    if let Some(pid) = pid {
        let in_job = crate::platform::assign_job(child);

        if let Ok(mut registry) = registry().lock() {
            registry.insert(
                pid,
                TrackedEntry {
                    label: label.into(),
                    in_job,
                },
            );
        }
    }
    TrackedProcess { pid }
}

/// Terminate a child and everything it spawned. CLI agents, MCP servers and
/// serve processes all start their own subprocesses, so killing only the
/// top-level shim is not enough.
pub fn kill_process_tree(pid: Option<u32>) {
    let Some(pid) = pid.filter(|pid| *pid != 0) else {
        return;
    };

    crate::platform::kill_tree(pid);
}

/// Kill every tracked child tree. Called from the app-exit hook and when the
/// main window closes.
pub fn kill_all() {
    let entries: Vec<(u32, bool)> = registry()
        .lock()
        .map(|registry| {
            registry
                .iter()
                .map(|(pid, entry)| (*pid, entry.in_job))
                .collect()
        })
        .unwrap_or_default();

    let job_terminated = crate::platform::terminate_job();
    for (pid, in_job) in &entries {
        if !*in_job || !job_terminated {
            kill_process_tree(Some(*pid));
        }
    }

    if let Ok(mut registry) = registry().lock() {
        registry.clear();
    }
}
