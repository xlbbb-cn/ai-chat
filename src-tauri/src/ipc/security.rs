//! Commands for `security` — thin forwarders to the domain module.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.

use crate::security::{InjectionProbe, UserInjectionReport};
use crate::{AppState, RequestHeader};
use tauri::State;

/// Probe the configured endpoint for a hidden system prompt / tool list.
///
/// The connection fields may be overridden so Settings can check values that
/// are not saved yet; nothing is written back. `include_dump` asks for the
/// model's own account even when the baseline token count looks clean.
#[tauri::command]
pub(crate) async fn run_injection_probe(
    state: State<'_, AppState>,
    api_base_url: Option<String>,
    api_key: Option<String>,
    model: Option<String>,
    custom_headers: Option<Vec<RequestHeader>>,
    include_dump: Option<bool>,
) -> Result<InjectionProbe, String> {
    crate::security::run_injection_probe(
        state.inner(),
        api_base_url,
        api_key,
        model,
        custom_headers,
        include_dump.unwrap_or(false),
    )
    .await
}

/// Per-request injection accounting for one conversation.
#[tauri::command]
pub(crate) fn get_user_injection_report(
    state: State<'_, AppState>,
    session_id: String,
    limit: Option<u32>,
    threshold: Option<u32>,
) -> Result<UserInjectionReport, String> {
    crate::security::user_injection_report(state.inner(), &session_id, limit, threshold)
}
