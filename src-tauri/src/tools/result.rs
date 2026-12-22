// What one tool call produced, in the shape the failure accounting needs.
//
// This layer used to judge success by reading the first word of the result:
// `turn_guard::tool_output_is_error` looks for an `Error` prefix, and every
// consumer — the transcript row, the failure budget, the write tracker — worked
// from that. The convention is fine for a tool that answers with a one-line
// report ("Successfully wrote …", a JSON payload, "Timer set"), and wrong for a
// tool whose result *is* the payload: `file_actions read` returns the file's
// text, `run_shell` returns stdout first, so reading a log that begins with
// "Error:" or grepping for the word made a successful call look like a failure —
// a red row in the transcript, and for a sub-agent a count against its budget.
//
// The handler is the only place that knows whether the call failed. This type
// is how it says so, and the consumers read the field instead of the text.

use super::execute::{truncate_tool_output, truncate_tool_output_to};

/// One finished tool call.
#[derive(Debug, Clone)]
pub(crate) struct ToolResult {
    /// What the model reads, already clipped to the context budget.
    pub text: String,
    /// The call failed, as reported by the handler that produced it — never
    /// re-derived from `text`.
    pub is_error: bool,
    /// Exit code, when the tool ran a process.
    pub exit_code: Option<i32>,
    /// `text` was clipped to the context budget before the model saw it.
    pub truncated: bool,
}

impl ToolResult {
    /// A call that did what it was asked to do.
    pub(crate) fn output(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: false,
            exit_code: None,
            truncated: false,
        }
    }

    /// A call that did not. `text` stays exactly what the model has always
    /// read; the verdict now rides along instead of being read back out of it.
    pub(crate) fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: true,
            exit_code: None,
            truncated: false,
        }
    }

    /// A finished process: the exit status *is* the verdict.
    pub(crate) fn process(text: impl Into<String>, exit_code: Option<i32>, success: bool) -> Self {
        Self {
            text: text.into(),
            is_error: !success,
            exit_code,
            truncated: false,
        }
    }

    /// A report-style result from a handler that still returns plain text.
    ///
    /// The `Error:` prefix is an accurate failure channel for every tool left
    /// on this path: they answer with a report *about* the call, not with the
    /// payload. `file_actions` and `run_shell` are the two that return the
    /// payload itself and they build this type directly — do not move a content
    /// tool back onto this constructor.
    pub(crate) fn report(text: impl Into<String>) -> Self {
        let text = text.into();
        let is_error = crate::turn_guard::tool_output_is_error(&text);
        Self {
            text,
            is_error,
            exit_code: None,
            truncated: false,
        }
    }

    /// Apply the context budget, recording whether it clipped.
    ///
    /// `outcome::measure` reports "clipped" from this flag instead of searching
    /// the text for the marker `truncate_tool_output` writes — which only
    /// matched for the one producer whose marker happened to be spelled there.
    pub(crate) fn clipped_to_budget(mut self) -> Self {
        let before = self.text.chars().count();
        self.text = truncate_tool_output(std::mem::take(&mut self.text));
        self.truncated = self.truncated || self.text.chars().count() != before;
        self
    }

    /// Clip to a caller-chosen character budget — a round-wide share rather
    /// than the per-result cap (see `llm_complete::engine`). A round of
    /// parallel calls otherwise spends the full per-result budget once per
    /// call, and every one of those characters becomes append text the
    /// provider prefills again on the next request.
    pub(crate) fn clip_to(&mut self, chars: usize) {
        if self.text.chars().count() <= chars {
            return;
        }
        self.text = truncate_tool_output_to(std::mem::take(&mut self.text), chars);
        self.truncated = true;
    }

    /// Append to the text the model will read (a notice, a hint).
    pub(crate) fn push_str(&mut self, extra: &str) {
        self.text.push_str(extra);
    }

    /// Did the call fail? A non-zero exit counts even when the handler was
    /// happy: a process that exits 1 failed at whatever it was doing.
    pub(crate) fn failed(&self) -> bool {
        self.is_error || self.exit_code.is_some_and(|code| code != 0)
    }

    /// Does this result count towards the failure budget?
    ///
    /// A Stop interrupts the tool that is still running, and its result then
    /// reads like an error ("cancelled by the user"). That is not the tool
    /// failing: counting it disabled a working tool for the rest of the session
    /// at exactly the moment the user asked to stop, and the next turn was left
    /// without the tools it needed to continue the plan.
    ///
    /// The rule lives with the type rather than with the text scan it replaced:
    /// `turn_guard::counts_as_failure` used to answer this by reading the first
    /// word, which is the same mistake the whole file is about.
    pub(crate) fn counts_as_failure(&self, turn_cancelled: bool) -> bool {
        !turn_cancelled && self.is_error
    }
}
