import { useEffect, useRef, useState } from "react";
import { getStartupMaintenanceState, onStartupMaintenance } from "../api";
import type { StartupMaintenancePhase } from "../types";

/**
 * Start screen (the boot veil) timing.
 *
 * The veil has no duration of its own: it leaves when the shell is ready
 * (theme, palette, glass and the first history page are applied) *and* the
 * launch maintenance pass (`tools/memory.rs`, database cleanup on start) has
 * settled, or when `START_VEIL_MAX_MS` passes — whichever comes first.
 *
 * `START_VEIL_MIN_MS` keeps a fast launch from flashing the veil for one frame,
 * `START_VEIL_MAX_MS` keeps a huge `chat.db` from holding the window: the pass
 * keeps going in the background, the veil does not wait for it.
 */
const START_VEIL_MIN_MS = 260;
const START_VEIL_MAX_MS = 12_000;

/**
 * The veil's fade *and* the shell's rise (`--t-dur` in `StartScreen.css`), plus
 * a frame of slack. After this the veil is unmounted.
 */
const START_VEIL_FADE_MS = 240;

/**
 * Set once the veil has closed, so a workspace switch, a backup restore or a
 * second config application can never bring it back — the veil belongs to the
 * launch, not to the session.
 */
let startVeilDone = false;

/** Whether a phase still has the launch working (the veil keeps waiting). */
export function isStartupMaintenanceBusy(phase: StartupMaintenancePhase | null): boolean {
  return phase === "checking" || phase === "compacting";
}

export interface StartupVeil {
  /** Never true again once this launch has already crossed the veil. */
  gone: boolean;
  leaving: boolean;
  /** The launch maintenance pass; `null` until its state has been read. */
  maintenancePhase: StartupMaintenancePhase | null;
  /** Call once the shell (theme, history, …) is applied; the veil waits for it. */
  markShellReady: () => void;
}

/**
 * Owns the boot veil's lifecycle. The caller renders `StartScreen` while
 * `gone` is false and calls `markShellReady()` when the shell is ready.
 */
export function useStartupVeil(): StartupVeil {
  const [shellReady, setShellReady] = useState(false);
  const [maintenancePhase, setMaintenancePhase] =
    useState<StartupMaintenancePhase | null>(null);
  const [veilLeaving, setVeilLeaving] = useState(false);
  const [veilGone, setVeilGone] = useState(startVeilDone);
  /** The veil's first commit — the floor below is measured from it. */
  const veilShownAt = useRef(performance.now());

  // The database pass starts in `setup`, possibly before this webview exists,
  // so subscribe first and *then* read: the command covers a phase whose event
  // already fired. A rejected read means `AppState` is not managed yet — one
  // retry covers that window, and `idle` is the safe reading afterwards because
  // a pass that starts later still arrives as an event.
  useEffect(() => {
    if (veilGone) return;
    let cancelled = false;
    const unlisten = onStartupMaintenance((state) => {
      if (!cancelled) setMaintenancePhase(state.phase);
    });
    const read = (retry: boolean) => {
      getStartupMaintenanceState()
        .then((state) => {
          if (!cancelled) setMaintenancePhase(state.phase);
        })
        .catch(() => {
          if (cancelled) return;
          if (retry) window.setTimeout(() => read(false), 120);
          else setMaintenancePhase("idle");
        });
    };
    read(true);
    return () => {
      cancelled = true;
      unlisten.then((fn) => fn()).catch(console.error);
    };
  }, [veilGone]);

  // The veil leaves when the shell is ready and the pass has settled;
  // `START_VEIL_MIN_MS` only keeps a fast launch from flashing it for a frame.
  useEffect(() => {
    if (veilGone || veilLeaving || !shellReady) return;
    if (maintenancePhase === null || isStartupMaintenanceBusy(maintenancePhase)) return;
    const wait = Math.max(0, START_VEIL_MIN_MS - (performance.now() - veilShownAt.current));
    const timer = window.setTimeout(() => {
      console.info(
        `[startup] veil: ready ${Math.round(performance.now())}ms, launch maintenance ${maintenancePhase}`,
      );
      setVeilLeaving(true);
    }, wait);
    return () => window.clearTimeout(timer);
  }, [shellReady, maintenancePhase, veilGone, veilLeaving]);

  // Ceiling: a rewrite that takes minutes must not hold the window. The pass
  // keeps going — it owns its connection and its blocking thread, so entering
  // later still waits for it (`isStartupMaintenanceBusy`).
  useEffect(() => {
    if (veilGone) return;
    const timer = window.setTimeout(() => setVeilLeaving(true), START_VEIL_MAX_MS);
    return () => window.clearTimeout(timer);
  }, [veilGone]);

  // Unmount after the fade. `startVeilDone` is module state: a workspace switch
  // remounts `App` and must not show the veil a second time.
  useEffect(() => {
    if (!veilLeaving) return;
    const timer = window.setTimeout(() => {
      startVeilDone = true;
      setVeilGone(true);
      performance.mark("boot:veil-hidden");
    }, START_VEIL_FADE_MS);
    return () => window.clearTimeout(timer);
  }, [veilLeaving]);

  return {
    gone: veilGone,
    leaving: veilLeaving,
    maintenancePhase,
    markShellReady: () => setShellReady(true),
  };
}
