/**
 * Main-window `listen()` over the backend's frame-batched event envelope.
 *
 * Backend `events::emit` no longer calls Tauri `emit` once per event: it packs
 * the events that fit in one frame into a single `app-event-batch` array so the
 * webview pays at most one `ExecuteScript` per frame per window. This module is
 * the other half of that contract — one native Tauri subscription to
 * `app-event-batch` per window, fanning items out to local `listen()` callbacks
 * in receipt order.
 *
 * Drop-in replacement for `listen` from `@tauri-apps/api/event` (every call site
 * in this repo uses the two-argument form). Keep `src/notify.tsx` on native
 * Tauri `listen` — that window deliberately stays on the native event pump.
 *
 * Importing this module has **no side effects** (headless probes bundle it in
 * Node): the native subscription is created lazily on the first `listen()`.
 */
import {
  listen as listenRaw,
  type Event,
  type UnlistenFn,
} from "@tauri-apps/api/event";

export type { Event, UnlistenFn } from "@tauri-apps/api/event";

/** Must match `events::APP_EVENT_BATCH` in `src-tauri/src/events.rs`. */
export const APP_EVENT_BATCH = "app-event-batch";

/** Must match `events::BatchItem` in `src-tauri/src/events.rs`. */
export interface BatchItem {
  name: string;
  payload: unknown;
}

type AnyHandler = (event: Event<unknown>) => void;

const callbacks = new Map<string, Map<number, AnyHandler>>();
let nextId = 1;
let subscribed: Promise<void> | null = null;

function dispatchBatch(items: BatchItem[]): void {
  if (!Array.isArray(items)) return;
  for (const item of items) {
    if (!item || typeof item.name !== "string") continue;
    const listeners = callbacks.get(item.name);
    if (!listeners || listeners.size === 0) continue;
    // Snapshot per item, not for the whole batch: an earlier item in the same
    // batch (e.g. `chat-done`) may have cleaned up this turn's listeners on
    // purpose, and later items must not reach them.
    for (const [id, cb] of Array.from(listeners.entries())) {
      if (!listeners.get(id)) continue;
      const evt: Event<unknown> = {
        event: item.name,
        id,
        payload: item.payload,
      };
      try {
        cb(evt);
      } catch (err) {
        // Keep the rest of the batch alive — one throwing listener used to run
        // in its own script eval and could never abort other events.
        console.error(`[events] listener for ${item.name} threw`, err);
      }
    }
  }
}

function ensureSubscribed(): void {
  if (subscribed) return;
  let entry: Promise<void> | null = null;
  entry = listenRaw<BatchItem[]>(APP_EVENT_BATCH, (e) => {
    dispatchBatch(e.payload);
  }).then(
    () => {},
    (err) => {
      // Both branches handled so this never becomes an unhandled rejection;
      // clearing `subscribed` lets a later listen() retry the subscription.
      if (subscribed === entry) subscribed = null;
      console.error("[events] failed to subscribe to app-event-batch", err);
    },
  );
  subscribed = entry;
}

export function listen<T>(
  event: string,
  handler: (event: Event<T>) => void,
): Promise<UnlistenFn> {
  ensureSubscribed();
  let byId = callbacks.get(event);
  if (!byId) {
    byId = new Map();
    callbacks.set(event, byId);
  }
  const id = nextId++;
  byId.set(id, handler as AnyHandler);
  let active = true;
  const unlisten: UnlistenFn = () => {
    if (!active) return;
    active = false;
    const map = callbacks.get(event);
    map?.delete(id);
    if (map && map.size === 0) callbacks.delete(event);
  };
  return Promise.resolve(unlisten);
}
