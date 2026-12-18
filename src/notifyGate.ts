/**
 * The notification card's inline answers for a blocked gate — which buttons a
 * blocked approval or question puts on the desktop card, and which waiting gate
 * they answer (`notify.tsx` renders the payload and never decides what it may
 * offer).
 *
 * The rules are the whole feature:
 *
 * - an approval offers allow / deny, unless it is a `sudo` ask — that one
 *   wants the password typed in, which only the in-app dialog can collect;
 * - a `todos ask` form offers its options only when the form is a single
 *   question and the whole option list fits the card's one button row. A
 *   free-text question, a multi-question form or a longer list stays
 *   click-to-open: the card never offers a partial choice set.
 */
import type { ConfirmRequest, NotifyAction, NotifyGate, TodoAskRequest } from "./types";

/** How many option buttons fit the card's single action row. */
export const MAX_CARD_ACTIONS = 3;

/** The approval buttons' labels, in the app's current UI language. */
export interface ConfirmLabels {
  allow: string;
  deny: string;
}

/** What a card needs to answer one blocked gate: the wait it names, and the
 *  buttons it offers. */
export interface GateCard {
  gate: NotifyGate;
  actions: NotifyAction[];
}

/**
 * An approval's two buttons, or `undefined` when the ask must be answered in
 * the in-app dialog (`sudo` — its allow button stays disabled until the
 * password field is filled).
 */
export function confirmCard(
  request: ConfirmRequest,
  labels: ConfirmLabels,
): GateCard | undefined {
  if (request.requires_auth === "sudo") return undefined;
  return {
    gate: { request_id: request.request_id },
    actions: [
      { id: "allow", label: labels.allow },
      { id: "deny", label: labels.deny, tone: "danger" },
    ],
  };
}

/**
 * A `todos ask` form's quick answers: every option of a single-question form,
 * when the list fits one row. Otherwise `undefined` (the card stays
 * click-to-open).
 */
export function askCard(request: TodoAskRequest): GateCard | undefined {
  if (request.questions.length !== 1) return undefined;
  const question = request.questions[0];
  const options = question.options ?? [];
  if (options.length === 0 || options.length > MAX_CARD_ACTIONS) return undefined;
  return {
    gate: { request_id: request.request_id, question_id: question.id },
    actions: options.map((option) => ({ id: option, label: option })),
  };
}
