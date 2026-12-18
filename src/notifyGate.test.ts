import { describe, expect, it } from "vitest";
import { MAX_CARD_ACTIONS, askCard, confirmCard } from "./notifyGate";
import type { ConfirmRequest, TodoAskRequest } from "./types";

const labels = { allow: "Allow", deny: "Deny" };

function approval(overrides: Partial<ConfirmRequest> = {}): ConfirmRequest {
  return {
    request_id: "confirm-1",
    session_id: "s1",
    reason: "Risk assessment: high",
    cmd_type: "bash",
    code: "rm -rf build",
    ...overrides,
  };
}

function ask(overrides: Partial<TodoAskRequest> = {}): TodoAskRequest {
  return {
    request_id: "todo-ask-1",
    session_id: "s1",
    questions: [{ id: "q1", title: "Which one?", options: ["A", "B"], allow_custom: false }],
    ...overrides,
  };
}

describe("confirmCard", () => {
  it("offers allow and deny, the deny in the danger tone", () => {
    expect(confirmCard(approval(), labels)).toEqual({
      gate: { request_id: "confirm-1" },
      actions: [
        { id: "allow", label: "Allow" },
        { id: "deny", label: "Deny", tone: "danger" },
      ],
    });
  });

  it("stays click-to-open for a sudo ask, whose password only the dialog can collect", () => {
    expect(confirmCard(approval({ requires_auth: "sudo" }), labels)).toBeUndefined();
  });

  it("still offers the buttons for an elevation ask", () => {
    expect(confirmCard(approval({ requires_auth: "elevation" }), labels)?.actions).toHaveLength(2);
  });
});

describe("askCard", () => {
  it("offers every option of a single-question form, the option text as the value", () => {
    expect(askCard(ask())).toEqual({
      gate: { request_id: "todo-ask-1", question_id: "q1" },
      actions: [
        { id: "A", label: "A" },
        { id: "B", label: "B" },
      ],
    });
  });

  it("offers nothing for a free-text question", () => {
    const free = ask({
      questions: [{ id: "q1", title: "Notes?", allow_custom: true }],
    });
    expect(askCard(free)).toBeUndefined();
  });

  it("offers nothing for a multi-question form", () => {
    const two = ask({
      questions: [
        { id: "q1", title: "Pick", options: ["A", "B"], allow_custom: false },
        { id: "q2", title: "Other", options: ["C"], allow_custom: false },
      ],
    });
    expect(askCard(two)).toBeUndefined();
  });

  it("offers nothing when the option list is longer than the card's row", () => {
    const many = Array.from({ length: MAX_CARD_ACTIONS + 1 }, (_, i) => `option ${i}`);
    const long = ask({
      questions: [{ id: "q1", title: "Pick", options: many, allow_custom: false }],
    });
    expect(askCard(long)).toBeUndefined();
  });

  it("offers the whole list when it exactly fills the row", () => {
    const full = Array.from({ length: MAX_CARD_ACTIONS }, (_, i) => `option ${i}`);
    const form = ask({
      questions: [{ id: "q1", title: "Pick", options: full, allow_custom: true }],
    });
    expect(askCard(form)?.actions).toHaveLength(MAX_CARD_ACTIONS);
  });
});
