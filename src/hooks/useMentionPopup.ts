import { useCallback, useMemo, useRef, useState } from "react";

/**
 * State machine shared by the three composer popups — `@file`, `/skill` and
 * `+agent`. Each of them is the same thing: a token under the caret opens a
 * popup, a (cached) list is loaded on first use, a query filters it, and an
 * index tracks the highlighted row. Only the data source, the token detector
 * and the gate differ, so those are the parameters.
 *
 * What stays with the caller: scoring the loaded options into `items`, and
 * accepting an item (that writes into the composer, which this hook never
 * touches). `sync` is called from the composer's change handler only — never
 * after a programmatic edit, or accepting an item would reopen the popup.
 */
export interface MentionPopupState {
  open: boolean;
  query: string;
  start: number;
}

/** What the detector reports for the token under the caret. */
export interface MentionToken {
  start: number;
  query: string;
}

const CLOSED: MentionPopupState = { open: false, query: "", start: 0 };

export function useMentionPopup<T>(opts: {
  /** Reads the option list (the whole loaded value); the hook caches it for `ttlMs`. */
  load: () => Promise<T>;
  ttlMs: number;
  /** The token under the caret, or `null` when there is none. */
  detect: (value: string, caret: number) => MentionToken | null;
  /** Reported by `sync`: while true, the popup is closed and stays closed. */
  blocked: () => boolean;
  /** A failed `load`. */
  onError: (err: unknown) => void;
}) {
  const [state, setState] = useState<MentionPopupState>(CLOSED);
  const [index, setIndex] = useState(0);
  const [options, setOptions] = useState<T | null>(null);
  const [loading, setLoading] = useState(false);
  const cache = useRef<{ at: number; options: T } | null>(null);
  const pending = useRef(false);

  const close = useCallback(() => {
    setState((prev) => (prev.open ? CLOSED : prev));
  }, []);

  /** Load the list unless a fresh copy is cached or a load is in flight. */
  const ensure = useCallback(async () => {
    if (pending.current) return;
    const cached = cache.current;
    if (cached && Date.now() - cached.at < opts.ttlMs) return;
    pending.current = true;
    setLoading(true);
    try {
      const loaded = await opts.load();
      cache.current = { at: Date.now(), options: loaded };
      setOptions(loaded);
    } catch (err) {
      opts.onError(err);
    } finally {
      pending.current = false;
      setLoading(false);
    }
  }, [opts.load, opts.onError, opts.ttlMs]);

  /** Open the popup for the token under the caret, or close it. */
  const sync = useCallback(
    (value: string, caret: number) => {
      if (opts.blocked()) {
        close();
        return;
      }
      const active = opts.detect(value, caret);
      if (!active) {
        close();
        return;
      }
      setState((prev) =>
        prev.open && prev.start === active.start && prev.query === active.query
          ? prev
          : { open: true, query: active.query, start: active.start },
      );
      setIndex(0);
      void ensure();
    },
    [close, ensure, opts.blocked, opts.detect],
  );

  /** Seed the cache from outside (a roster the app already loaded elsewhere). */
  const prime = useCallback((loaded: T) => {
    cache.current = { at: Date.now(), options: loaded };
    setOptions(loaded);
  }, []);

  /** Drop the cached list; the next `sync` loads it again (workspace switch). */
  const invalidate = useCallback(() => {
    cache.current = null;
    setOptions(null);
  }, []);

  return useMemo(
    () => ({ state, setState, index, setIndex, options, loading, ensure, sync, close, prime, invalidate }),
    [state, index, options, loading, ensure, sync, close, prime, invalidate],
  );
}
