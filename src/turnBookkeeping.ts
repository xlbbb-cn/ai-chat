/**
 * The pure part of the turn bookkeeping the main window keeps: which
 * conversation a blocking gate belongs to, and how a reconcile sweep merges the
 * backend's list of running turns into the local one.
 *
 * Nothing here touches React, the backend or the DOM — `App` holds the state and
 * receives the events, this decides. Keeping the decisions separate is what lets
 * `./.data/scripts/turn-bookkeeping-probe` check their invariants (one gate per
 * conversation, a turn that started mid-sweep survives it, an unchanged sweep
 * re-renders nothing) without starting the app.
 */

// ─── Blocking gates, one per conversation ────────────────────────────────────

/**
 * What every gate payload carries for routing: the id that answers exactly this
 * ask, and — when the backend knows it — the conversation the ask came from.
 */
export type GatePayload = { request_id: string; session_id?: string | null };

/**
 * Which conversation a gate belongs to: its own `session_id`, or — for a
 * payload that names none (the foreground path of an older caller) — the one
 * that was on screen when it arrived.
 */
export function gateKey(
  sessionId: string | null | undefined,
  fallback: string,
): string {
  return sessionId ?? fallback;
}

/**
 * Put a gate into the map of its conversation, or drop it (`null`). Returns
 * the same object when nothing changes, so a repeated event never re-renders.
 */
export function putGate<T extends GatePayload>(
  gates: Record<string, T>,
  key: string,
  gate: T | null,
): Record<string, T> {
  if (gate) {
    if (gates[key] === gate) return gates;
    return { ...gates, [key]: gate };
  }
  if (!(key in gates)) return gates;
  const next = { ...gates };
  delete next[key];
  return next;
}

/**
 * Drop a gate by request id wherever it sits. The backend names the id when it
 * closes a wait, and the conversation it belonged to may be any of them — the
 * id is the only thing both sides agree on after a session switch.
 */
export function dropGate<T extends GatePayload>(
  gates: Record<string, T>,
  requestId: string,
): Record<string, T> {
  const hit = Object.keys(gates).find((key) => gates[key].request_id === requestId);
  return hit === undefined ? gates : putGate(gates, hit, null);
}

/** Restore every open gate after a webview reload, keyed by conversation. */
export function gatesBySession<T extends GatePayload>(
  list: T[],
  fallback: string,
): Record<string, T> {
  const gates: Record<string, T> = {};
  for (const gate of list) {
    gates[gateKey(gate.session_id, fallback)] = gate;
  }
  return gates;
}

// ─── Running turns ───────────────────────────────────────────────────────────

/** A turn this window believes is running, keyed by conversation. */
export type RunningSession = {
  turn_id: string;
  started_at_ms: number;
  /** Model this turn runs with (the backend freezes it); absent until a
   *  `turn-state` carrying it arrives. */
  model?: string;
  /** Thinking depth it actually runs with; absent before the backend
   *  publishes it (and when the provider default applies). */
  effort?: string;
};

/**
 * The fields a reconcile needs from `list_active_turns`, spelled structurally so
 * this module stays free of the Tauri api (the probe bundles it without stubs).
 */
export type ReconciledTurn = {
  session_id: string;
  turn_id: string;
  started_at_ms: number;
  model?: string;
  reasoning_effort?: string | null;
};

/**
 * Merge the backend's authoritative list into the local map.
 *
 * `askedAt` is when the list was requested: a turn that *started* after that
 * cannot be in the answer, so its absence proves nothing and its local entry is
 * kept — the next sweep asks later and drops it if it really is gone.
 *
 * An entry the list agrees about keeps its object identity, and an unchanged
 * merge returns `prev` itself: this runs every 10 s while a turn streams, and a
 * fresh object would re-render the whole window each time for no change.
 *
 * `stopped` maps a conversation to the turn id the user pressed Stop on. The
 * backend keeps that turn in its registry until it unwinds — a provider request
 * or a blocking tool can take minutes — and a list asked *before* the click
 * still names it. Neither may hand the turn back to the interface: the badge,
 * its clock and the Stop button were dropped by the click itself.
 */
export function mergeRunningSessions(
  prev: Record<string, RunningSession>,
  turns: ReconciledTurn[],
  askedAt: number,
  stopped?: Map<string, string>,
): Record<string, RunningSession> {
  const live = new Set(turns.map((turn) => turn.session_id));
  const next: Record<string, RunningSession> = {};
  for (const [sid, entry] of Object.entries(prev)) {
    if (!live.has(sid) && entry.started_at_ms < askedAt) continue;
    next[sid] = entry;
  }
  for (const turn of turns) {
    // The local entry wins: it is the one the turn's own events keep updating.
    if (next[turn.session_id]) continue;
    // A turn the user stopped stays stopped, whatever the registry still holds.
    if (stopped?.get(turn.session_id) === turn.turn_id) continue;
    next[turn.session_id] = {
      turn_id: turn.turn_id,
      started_at_ms: turn.started_at_ms,
      model: turn.model,
      effort: turn.reasoning_effort ?? undefined,
    };
  }
  // Kept entries are the same objects, dropped and added ones change the key
  // set, so identity per key is an exact comparison.
  const keys = Object.keys(next);
  if (keys.length === Object.keys(prev).length) {
    let same = true;
    for (const key of keys) {
      if (prev[key] !== next[key]) {
        same = false;
        break;
      }
    }
    if (same) return prev;
  }
  return next;
}

/**
 * Forget the Stop marks the backend no longer lists.
 *
 * A mark has to survive exactly as long as the registry keeps publishing the
 * turn it names: once that turn is gone (or the session moved on to a different
 * turn id) the mark can hide nothing, and keeping it would grow the map by one
 * entry per stopped turn of the session. Returns `stopped` itself when nothing
 * changed, so the caller's ref never churns for free.
 */
export function pruneStoppedTurns(
  stopped: Map<string, string>,
  turns: ReconciledTurn[],
): Map<string, string> {
  if (stopped.size === 0) return stopped;
  const listed = new Map(turns.map((turn) => [turn.session_id, turn.turn_id]));
  let next: Map<string, string> | null = null;
  for (const [sessionId, turnId] of stopped) {
    if (listed.get(sessionId) === turnId) continue;
    next ??= new Map(stopped);
    next.delete(sessionId);
  }
  return next ?? stopped;
}
