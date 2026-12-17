//! Database commands, run off the UI thread.
//!
//! A `#[tauri::command]` that is not `async` is called on the thread that
//! received the IPC message — on Windows the main thread, the one that also
//! pumps the window's messages. Every database command shares one
//! `Mutex<Connection>` (`AppState::db`) for the whole process, so a command
//! that waits for that lock is a window that stops repainting: five seconds of
//! it is the ghosted "not responding" window, which is what a launch pass
//! holding the connection for its `quick_check` or `VACUUM` used to cause, and
//! what any long write (`delete_history` of a large conversation, `clear_logs`,
//! a compaction) still could.
//!
//! [`db`] awaits the same call on the blocking pool instead, so the wait costs
//! a pool thread and nothing the user can see. The bodies stay where they are
//! (`crate::db::*`): the plugin bridge dispatches them on its own thread and
//! calls the domain module directly, so nothing here is needed there.

use tauri::Manager;

/// Run a database call on the blocking pool and await its result.
///
/// `f` receives the app handle and the managed state, so a command that needs
/// only the connection and one that also cancels timers or logs (`delete_history`)
/// share one helper. A task that panicked is re-raised with its own payload: on
/// the main thread that panic would have been the command's, and turning it into
/// the `Err` string of whichever command happened to wrap it would lose the
/// message.
pub(crate) async fn db<R, F>(app: &tauri::AppHandle, f: F) -> R
where
    R: Send + 'static,
    F: FnOnce(&tauri::AppHandle, tauri::State<'_, crate::AppState>) -> R + Send + 'static,
{
    let app = app.clone();
    match tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<crate::AppState>();
        f(&app, state)
    })
    .await
    {
        Ok(value) => value,
        Err(tauri::Error::JoinError(err)) if err.is_panic() => {
            std::panic::resume_unwind(err.into_panic())
        }
        // Not a panic: the runtime is shutting down and dropped the task.
        Err(err) => panic!("database task failed: {err}"),
    }
}
