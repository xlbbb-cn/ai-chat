//! Per-agent instance gate for `AgentOrchestration::max_per_agent`.
//!
//! The cap has to hold across every path that starts a sub-agent instance —
//! planner-dispatched mission tasks and a `call_subagent` tool round that
//! starts several instances of one agent at once — so the live count lives in
//! one process-wide gate rather than inside either scheduler. The mission's
//! `DagSchedule` still defers capped agents before it spends a concurrency
//! slot (it can see its own pending graph); this gate is the shared truth
//! every running instance holds a place in while it runs.
//!
//! `max_per_agent == 0` means no cap: acquiring is always granted at once. The
//! count is still kept so a cap switched on later starts from the truth.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::util::lock_recover;

#[derive(Clone, Default)]
pub(crate) struct AgentSlots {
    inner: Arc<SlotsInner>,
}

#[derive(Default)]
struct SlotsInner {
    counts: Mutex<HashMap<String, usize>>,
    notify: tokio::sync::Notify,
}

/// One held instance place. Dropping it — the run ends, fails, is cancelled,
/// or its task panics and unwinds — releases the place, so no path can leak
/// the count.
pub(crate) struct AgentSlotGuard {
    slots: AgentSlots,
    agent_id: String,
}

impl Drop for AgentSlotGuard {
    fn drop(&mut self) {
        self.slots.release(&self.agent_id);
    }
}

impl AgentSlots {
    /// Instances of `agent_id` holding a place right now.
    #[cfg(test)]
    pub(crate) fn running(&self, agent_id: &str) -> usize {
        lock_recover(&self.inner.counts)
            .get(agent_id)
            .copied()
            .unwrap_or(0)
    }

    /// Take a place without waiting. `None` when `cap > 0` and the agent
    /// already has `cap` instances running.
    pub(crate) fn try_acquire(&self, agent_id: &str, cap: usize) -> Option<AgentSlotGuard> {
        let mut counts = lock_recover(&self.inner.counts);
        let count = counts.entry(agent_id.to_string()).or_insert(0);
        if cap > 0 && *count >= cap {
            return None;
        }
        *count += 1;
        drop(counts);
        Some(AgentSlotGuard {
            slots: self.clone(),
            agent_id: agent_id.to_string(),
        })
    }

    /// Wait for a place. Returns `None` when `cancelled` is set while waiting:
    /// a stopped turn or mission must never hang on the gate. A release or a
    /// cancel is noticed within one short poll interval (the release also
    /// wakes the wait immediately).
    pub(crate) async fn acquire(
        &self,
        agent_id: &str,
        cap: usize,
        cancelled: &AtomicBool,
    ) -> Option<AgentSlotGuard> {
        loop {
            if cancelled.load(Ordering::SeqCst) {
                return None;
            }
            if let Some(guard) = self.try_acquire(agent_id, cap) {
                return Some(guard);
            }
            // Register for the wake-up before re-checking, or a release in
            // between would be lost and the waiter would sleep a full tick.
            let notified = self.inner.notify.notified();
            tokio::pin!(notified);
            if let Some(guard) = self.try_acquire(agent_id, cap) {
                return Some(guard);
            }
            tokio::select! {
                _ = &mut notified => {}
                _ = tokio::time::sleep(Duration::from_millis(200)) => {}
            }
        }
    }

    fn release(&self, agent_id: &str) {
        {
            let mut counts = lock_recover(&self.inner.counts);
            if let Some(count) = counts.get_mut(agent_id) {
                *count = count.saturating_sub(1);
            }
        }
        self.inner.notify.notify_waiters();
    }
}

/// The one gate every sub-agent instance goes through.
pub(crate) fn agent_slots() -> &'static AgentSlots {
    static SLOTS: OnceLock<AgentSlots> = OnceLock::new();
    SLOTS.get_or_init(AgentSlots::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn try_acquire_respects_the_cap_and_releases_on_drop() {
        let slots = AgentSlots::default();
        let first = slots.try_acquire("cli-a", 1).expect("first place");
        assert!(slots.try_acquire("cli-a", 1).is_none(), "cap reached");
        assert_eq!(slots.running("cli-a"), 1);
        assert!(
            slots.try_acquire("cli-b", 1).is_some(),
            "another agent is unaffected by the cap"
        );
        drop(first);
        assert_eq!(slots.running("cli-a"), 0);
        assert!(
            slots.try_acquire("cli-a", 1).is_some(),
            "dropping the guard released the place"
        );
    }

    #[test]
    fn cap_zero_never_blocks_and_still_counts() {
        let slots = AgentSlots::default();
        let guards: Vec<AgentSlotGuard> = (0..8)
            .map(|_| slots.try_acquire("same", 0).expect("uncapped"))
            .collect();
        assert_eq!(slots.running("same"), 8);
        drop(guards);
        assert_eq!(slots.running("same"), 0);
    }

    #[test]
    fn cap_two_lets_two_instances_run_and_holds_the_third() {
        let slots = AgentSlots::default();
        let a = slots.try_acquire("same", 2).expect("first instance");
        let b = slots.try_acquire("same", 2).expect("second instance");
        assert!(slots.try_acquire("same", 2).is_none(), "third waits");
        drop(b);
        assert!(
            slots.try_acquire("same", 2).is_some(),
            "a freed place returns"
        );
        drop(a);
    }

    #[tokio::test]
    async fn acquire_waits_for_a_release_then_proceeds() {
        let slots = AgentSlots::default();
        let held = slots.try_acquire("x", 1).expect("holder");

        let waiter_slots = slots.clone();
        let waiter = tokio::spawn(async move {
            let cancelled = AtomicBool::new(false);
            waiter_slots.acquire("x", 1, &cancelled).await.is_some()
        });
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished(), "the cap holds the waiter back");
        drop(held);
        assert!(
            waiter.await.expect("waiter joins"),
            "the release let the waiter in"
        );
        assert_eq!(slots.running("x"), 0, "the waiter's guard was dropped");
    }

    #[tokio::test]
    async fn acquire_returns_none_when_cancelled_while_waiting() {
        let slots = AgentSlots::default();
        let _held = slots.try_acquire("x", 1).expect("holder");

        let waiter_slots = slots.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let waiter =
            tokio::spawn(
                async move { waiter_slots.acquire("x", 1, flag.as_ref()).await.is_some() },
            );
        tokio::time::sleep(Duration::from_millis(60)).await;
        cancelled.store(true, Ordering::SeqCst);
        let acquired = tokio::time::timeout(Duration::from_secs(2), waiter)
            .await
            .expect("cancel wakes the waiter")
            .expect("waiter joins");
        assert!(!acquired, "a cancelled wait hands back no place");
        assert_eq!(slots.running("x"), 1, "the holder still owns its place");
    }
}
