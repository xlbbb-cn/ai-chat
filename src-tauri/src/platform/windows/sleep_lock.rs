//! Windows sleep lock: `SetThreadExecutionState` on one dedicated worker thread.

use std::sync::{mpsc, OnceLock};
use windows_sys::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
};

/// `ES_CONTINUOUS` is scoped to the calling thread: the assertion only lives
/// for as long as the same thread keeps issuing it. Every request therefore
/// runs through one dedicated worker that stays alive for the rest of the
/// app's lifetime.
static REQUESTS: OnceLock<mpsc::Sender<bool>> = OnceLock::new();

pub(crate) fn apply(on: bool) -> Result<(), String> {
    let requests = REQUESTS.get_or_init(spawn_worker);
    requests
        .send(on)
        .map_err(|_| "sleep-lock power worker exited".to_string())
}

fn spawn_worker() -> mpsc::Sender<bool> {
    let (sender, receiver) = mpsc::channel::<bool>();
    // The JoinHandle is dropped (the thread stays detached): terminate with the
    // process, together with every other app-owned resource. If the spawn itself
    // fails, the closure — and with it the receiver — is dropped too, so `send`
    // fails fast from then on.
    let _ = std::thread::Builder::new()
        .name(crate::events::SLEEP_LOCK.to_string())
        .spawn(move || {
            while let Ok(on) = receiver.recv() {
                let flags = ES_CONTINUOUS | if on { ES_SYSTEM_REQUIRED } else { 0 };
                // 0 = the call failed; any other value would be the previous
                // state, which nobody needs.
                if unsafe { SetThreadExecutionState(flags) } == 0 {
                    eprintln!("sleep-lock: SetThreadExecutionState({flags:#010x}) failed");
                }
            }
        });
    sender
}
