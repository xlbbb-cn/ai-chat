import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  enterVoiceBar,
  exitVoiceBar,
  onAsrError,
  onAsrState,
  onAsrText,
  resizeVoiceBar,
  startVoiceDictation,
  stopVoiceDictation,
} from "../api";
import {
  getConfig,
  saveConfig,
} from "../api";
import { patchConfigSave } from "../configSave";
import { FontAwesomeIcon, faSpinner } from "../icons";
import { useI18n } from "../i18n";
import type { ChatInjection, Message } from "../types";
import { currentGlassEffect } from "../utils/theme";
import {
  DictationPauseWatcher,
  MAX_VOICE_TOOL_ROWS,
  VOICE_BARGE_IN_ARM_DELAY_MS,
  VOICE_BARGE_IN_SETTLE_MS,
  VOICE_DICTATION_TOGGLE_GAP_MS,
  VOICE_TURN_START_GRACE_MS,
  extractLatestTurnProcess,
  initialVoiceLoopState,
  isBargeInWorthy,
  isModelInitializing,
  meaningfulCharCount,
  messagePlainText,
  thinkingStageForElapsed,
  transitionVoiceLoop,
  type VoiceEffect,
  type VoiceLoopEvent,
  type VoiceLoopState,
} from "../utils/voiceDictation";
import {
  DEFAULT_MIC_SHORTCUT,
  formatShortcut,
  matchesShortcut,
  parseShortcut,
  type ShortcutChord,
} from "../utils/shortcut";
import { RabbitFace } from "./RabbitFace";
import "./VoiceInputBar.css";

function settleVibrancyAttr(kind: string | null) {
  const root = document.documentElement;
  if (kind) {
    root.setAttribute("data-vibrancy", kind);
    root.removeAttribute("data-glass-fallback");
  } else {
    root.removeAttribute("data-vibrancy");
    root.setAttribute("data-glass-fallback", "");
  }
}

function autoSizeTextarea(el: HTMLTextAreaElement | null) {
  if (!el) return;
  el.style.height = "auto";
  const next = Math.min(Math.max(el.scrollHeight, 28), 120);
  el.style.height = `${next}px`;
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/**
 * Main-window voice mode: the real window shrinks into this top-centred
 * capsule and drives whichever dictation engine `voice_input.engine` picks:
 * the local SenseVoice engine (the transcript arrives as `asr-text` events)
 * or OS dictation (Windows Win+H, macOS startDictation:). Supports continuous
 * multi-turn listening, live thinking output with a ticking clock, spoken or
 * typed additions to the running turn (`inject-text`), and a stop button that
 * interrupts the answer.
 */
export function VoiceInputBar({
  messages,
  streaming,
  noticeText,
  pendingInjections,
  onSendUser,
  onInterrupt,
  onInject,
  onClose,
}: {
  messages: Message[];
  streaming: boolean;
  noticeText?: string | null;
  pendingInjections: ChatInjection[];
  onSendUser: (text: string) => void | Promise<void>;
  onInterrupt: () => Promise<void> | void;
  onInject: (text: string) => Promise<void> | void;
  onClose: () => void;
}) {
  const { t } = useI18n();
  const [loop, setLoop] = useState<VoiceLoopState>(() => initialVoiceLoopState());
  const [dictationUiOn, setDictationUiOn] = useState(false);
  const [bargeInReady, setBargeInReady] = useState(false);
  const [inputText, setInputText] = useState("");
  const [elapsedSec, setElapsedSec] = useState(0);
  const [localError, setLocalError] = useState<string | null>(null);
  const [asrInitializing, setAsrInitializing] = useState(false);
  const [micShortcut, setMicShortcut] = useState<ShortcutChord | null>(() =>
    parseShortcut(DEFAULT_MIC_SHORTCUT),
  );

  const loopRef = useRef(loop);
  loopRef.current = loop;
  const dictationOnRef = useRef(false);
  const bargeInArmedRef = useRef(false);
  const bargeInReadyRef = useRef(false);
  const composingRef = useRef(false);
  const closingRef = useRef(false);
  const streamingPropRef = useRef(streaming);
  streamingPropRef.current = streaming;

  const barRef = useRef<HTMLDivElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const thinkingBodyRef = useRef<HTMLDivElement>(null);
  const toolsRef = useRef<HTMLDivElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const timersRef = useRef<Set<ReturnType<typeof setTimeout>>>(new Set());
  const dictationBaseRef = useRef("");
  const voiceOpsRef = useRef<Promise<unknown>>(Promise.resolve());
  const sawStreamingRef = useRef(false);
  const turnClockRoundRef = useRef<number>(-1);
  const turnStartAtRef = useRef<number>(Date.now());
  const watcherRef = useRef<DictationPauseWatcher | null>(null);
  const engineRef = useRef("local");
  const applyTransitionRef = useRef<(event: VoiceLoopEvent) => void>(() => {});
  const micShortcutRef = useRef<ShortcutChord | null>(micShortcut);
  micShortcutRef.current = micShortcut;

  if (!watcherRef.current) {
    watcherRef.current = new DictationPauseWatcher(() => {
      if (closingRef.current) return;
      const phase = loopRef.current.phase;
      const text = textareaRef.current?.value ?? "";
      if (phase === "listening") {
        applyTransitionRef.current({ type: "wave-click", text });
        return;
      }
      // Model output: more than one speech token, followed by the 2 s settle
      // with no newer transcript, counts as new information — add it to the
      // running turn (the composer's 追加) instead of stopping the answer.
      if ((phase === "thinking" || phase === "responding") && bargeInArmedRef.current) {
        if (isBargeInWorthy(text)) {
          applyTransitionRef.current({ type: "inject-input", text });
        } else {
          // A one-token blip is not new information; let later words re-arm.
          watcherRef.current?.reset();
        }
      }
    }, VOICE_BARGE_IN_SETTLE_MS);
  }

  const process = useMemo(() => extractLatestTurnProcess(messages), [messages]);
  const lastUserText = useMemo(() => {
    for (let i = messages.length - 1; i >= 0; i -= 1) {
      if (messages[i].role === "user") return messagePlainText(messages[i].content).trim();
    }
    return "";
  }, [messages]);
  const visibleInjections = useMemo(() => {
    const pendingIds = new Set(pendingInjections.map((item) => item.id));
    const byId = new Map<string, ChatInjection>();
    for (const item of [...(process?.injections ?? []), ...pendingInjections]) {
      byId.set(item.id, item);
    }
    return [...byId.values()]
      .sort((a, b) => a.created_at_ms - b.created_at_ms)
      .map((item) => ({ item, pending: pendingIds.has(item.id) }));
  }, [process, pendingInjections]);
  const isOutputPhase = loop.phase === "thinking" || loop.phase === "responding";
  // A finished turn keeps its process panel on screen — `turn-finished` holds
  // `submittedText` — until the next submit replaces it with the new prompt.
  const showExpanded = isOutputPhase || loop.submittedText.length > 0;

  const later = (fn: () => void, ms: number) => {
    const id = setTimeout(() => {
      timersRef.current.delete(id);
      fn();
    }, ms);
    timersRef.current.add(id);
  };

  const clearLater = () => {
    for (const id of timersRef.current) clearTimeout(id);
    timersRef.current.clear();
  };

  // Dictation start/stop commands are chained so a fast shortcut double-press
  // lands in the order it was pressed — the last state wins.
  const runVoiceOp = <T,>(op: () => Promise<T>): Promise<T> => {
    const next = voiceOpsRef.current.then(op, op);
    voiceOpsRef.current = next.catch(() => undefined);
    return next;
  };

  const setBargeInArmed = (armed: boolean) => {
    bargeInArmedRef.current = armed;
    bargeInReadyRef.current = armed;
    setBargeInReady(armed);
  };

  const focusDictationField = () => {
    const el = textareaRef.current;
    if (!el) return;
    el.focus({ preventScroll: true });
    const end = el.value.length;
    try {
      el.setSelectionRange(end, end);
    } catch {
      /* programmatic focus selection */
    }
  };

  const setTextareaValue = (value: string) => {
    const el = textareaRef.current;
    if (el) {
      el.value = value;
      autoSizeTextarea(el);
    }
    setInputText(value);
  };

  const markDictationState = (on: boolean) => {
    dictationOnRef.current = on;
    setDictationUiOn(on);
  };

  const restartDictationForRound = async (
    roundId: number,
    clearInput: boolean,
    freshSession: boolean,
  ) => {
    if (closingRef.current || roundId !== loopRef.current.roundId) return;
    if (loopRef.current.micOff) return;
    const startPhase = loopRef.current.phase;
    // Speech already dictated into the field while the answer was wrapping up
    // is the user's sentence: keep the live dictation round (a fresh worker
    // round would drop it from the transcript) and let the pause watcher send
    // it after the 2 s settle.
    const pendingText = textareaRef.current?.value ?? "";
    if (
      clearInput &&
      startPhase === "listening" &&
      dictationOnRef.current &&
      pendingText.trim().length > 0
    ) {
      focusDictationField();
      setBargeInArmed(false);
      watcherRef.current?.reset();
      watcherRef.current?.update(pendingText, false);
      return;
    }
    if (clearInput) {
      setTextareaValue("");
      dictationBaseRef.current = "";
      watcherRef.current?.reset();
    } else {
      // Continuing a paused / muted round keeps what the field already holds;
      // the local engine writes its round transcript after this prefix.
      dictationBaseRef.current = textareaRef.current?.value ?? "";
    }
    focusDictationField();

    // Only send `Win+H` off when we believe it is on — blind toggles would
    // invert the OS dictation state.
    if (dictationOnRef.current || freshSession) {
      if (dictationOnRef.current) {
        try {
          await runVoiceOp(() => stopVoiceDictation());
        } catch {
          /* best effort */
        }
        markDictationState(false);
        if (freshSession) {
          await sleep(VOICE_DICTATION_TOGGLE_GAP_MS);
        }
      }
    }

    if (
      closingRef.current ||
      roundId !== loopRef.current.roundId ||
      loopRef.current.micOff
    ) {
      return;
    }
    try {
      await runVoiceOp(() => startVoiceDictation());
    } catch (err) {
      markDictationState(false);
      if (roundId === loopRef.current.roundId) setLocalError(String(err));
      return;
    }
    if (
      closingRef.current ||
      roundId !== loopRef.current.roundId ||
      loopRef.current.micOff
    ) {
      return;
    }

    markDictationState(true);
    setLocalError(null);
    const nowPhase = loopRef.current.phase;
    if (nowPhase === "thinking" || nowPhase === "responding") {
      // Barge-in window during model output: give OS voice typing a moment
      // to open and drop any residual tail before listening for interruption.
      setBargeInArmed(false);
      later(() => {
        if (
          closingRef.current ||
          roundId !== loopRef.current.roundId ||
          loopRef.current.micOff
        ) {
          return;
        }
        const p = loopRef.current.phase;
        if (p === "thinking" || p === "responding") setBargeInArmed(true);
      }, VOICE_BARGE_IN_ARM_DELAY_MS);
    } else {
      setBargeInArmed(false);
      watcherRef.current?.reset();
    }
  };

  const toggleContinuous = () => {
    const next = !loopRef.current.continuous;
    applyTransitionRef.current({ type: "set-continuous", value: next });
    // Write the footer switch back to the Settings field so the checkbox and
    // the capsule never disagree.
    void (async () => {
      try {
        const persisted = await getConfig();
        const owned = {
          voice_input: {
            ...(persisted.voice_input ?? {}),
            continuous: next,
          },
        };
        await saveConfig(patchConfigSave(owned, persisted));
      } catch {
        /* in-memory toggle still applies for this session */
      }
    })();
  };

  const runEffects = async (effects: VoiceEffect[], roundId: number) => {
    // Sequential on purpose: e.g. `interrupt-turn` must finish stopping the
    // old turn before a scheduled `restart-dictation` reopens the mic.
    for (const effect of effects) {
      switch (effect.type) {
        case "stop-dictation": {
          watcherRef.current?.lock();
          setBargeInArmed(false);
          try {
            await runVoiceOp(() => stopVoiceDictation());
          } catch {
            /* keep restoring state */
          }
          markDictationState(false);
          break;
        }

        case "submit-text": {
          watcherRef.current?.lock();
          setBargeInArmed(false);
          setTextareaValue("");
          dictationBaseRef.current = "";
          try {
            await runVoiceOp(() => stopVoiceDictation());
          } catch {
            /* keep sending text */
          }
          markDictationState(false);
          textareaRef.current?.blur();
          await onSendUserRef.current(effect.text);
          break;
        }

        case "inject-text": {
          // Added to the running turn instead of stopping it: clear the field,
          // restart the local worker round so the already-spoken words are not
          // transcribed again, and re-arm the settle watcher — the mic stays
          // live for the next addition.
          setTextareaValue("");
          dictationBaseRef.current = "";
          watcherRef.current?.reset();
          const injected = Promise.resolve(onInjectRef.current(effect.text)).catch(() => {});
          if (dictationOnRef.current && engineRef.current !== "system") {
            try {
              await runVoiceOp(() => startVoiceDictation());
            } catch {
              /* keep the live dictation round */
            }
          }
          focusDictationField();
          await injected;
          break;
        }

        case "schedule-barge-in": {
          later(() => {
            void restartDictationForRound(roundId, true, false);
          }, effect.delayMs);
          break;
        }

        case "interrupt-turn": {
          watcherRef.current?.lock();
          setBargeInArmed(false);
          try {
            await Promise.resolve(onInterruptRef.current());
          } catch {
            /* stopping an already-finished turn is fine */
          }
          break;
        }

        case "restart-dictation": {
          if (effect.delayMs > 0) {
            later(() => {
              void restartDictationForRound(roundId, effect.clearInput, true);
            }, effect.delayMs);
          } else {
            await restartDictationForRound(roundId, effect.clearInput, true);
          }
          break;
        }
      }
    }
  };

  // Latest-callback refs so timers never capture stale props.
  const onSendUserRef = useRef(onSendUser);
  onSendUserRef.current = onSendUser;
  const onInterruptRef = useRef(onInterrupt);
  onInterruptRef.current = onInterrupt;
  const onInjectRef = useRef(onInject);
  onInjectRef.current = onInject;

  const applyTransition = (event: VoiceLoopEvent) => {
    if (closingRef.current) return;
    const prev = loopRef.current;
    const result = transitionVoiceLoop(prev, event);
    const next = result.state;
    if (next === prev && result.effects.length === 0) return;

    if (
      (prev.phase === "thinking" || prev.phase === "responding") &&
      next.phase !== "thinking" &&
      next.phase !== "responding"
    ) {
      // Leaving the answer: a settle timer armed by speech heard during output
      // must not fire against the phase the capsule just moved to.
      watcherRef.current?.lock();
    }
    if (
      next.roundId !== prev.roundId ||
      result.effects.some((e) => e.type === "stop-dictation")
    ) {
      clearLater();
      if (next.phase !== "thinking" && next.phase !== "responding") {
        setBargeInArmed(false);
      }
    }
    loopRef.current = next;
    setLoop(next);
    void runEffects(result.effects, next.roundId);
  };
  applyTransitionRef.current = applyTransition;

  // Model stream lifecycle -> loop state. Late `streaming` flips belonging to
  // an already interrupted round are ignored once phase is back to listening.
  useEffect(() => {
    if (!isOutputPhase) return;
    const hasAnswer = (process?.answer ?? "").trim().length > 0;
    if (streaming) {
      sawStreamingRef.current = true;
      applyTransitionRef.current({ type: "stream-phase", hasAnswer });
      return;
    }
    if (sawStreamingRef.current) {
      sawStreamingRef.current = false;
      applyTransitionRef.current({ type: "turn-finished" });
      return;
    }
    const roundId = loopRef.current.roundId;
    const timer = setTimeout(() => {
      if (
        !closingRef.current &&
        !streamingPropRef.current &&
        loopRef.current.roundId === roundId &&
        (loopRef.current.phase === "thinking" || loopRef.current.phase === "responding")
      ) {
        applyTransitionRef.current({ type: "turn-finished" });
      }
    }, VOICE_TURN_START_GRACE_MS);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [streaming, isOutputPhase, loop.roundId, Boolean(process?.answer?.trim())]);

  // A turn started outside the capsule — typically the auto-sent prompt of an
  // undelivered injection — becomes the capsule's output round so status,
  // progress panel and barge-in stay in step instead of listening over it.
  useEffect(() => {
    if (!streaming) return;
    const phase = loopRef.current.phase;
    if (phase !== "listening" && phase !== "paused") return;
    watcherRef.current?.lock();
    applyTransitionRef.current({ type: "external-turn", text: lastUserText });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [streaming]);

  // Ticking clock for the thinking/answering header so silence never looks frozen.
  useEffect(() => {
    if (!isOutputPhase) return;
    if (loop.phase === "thinking" || turnClockRoundRef.current !== loop.roundId) {
      if (loop.phase === "thinking" || turnClockRoundRef.current !== loop.roundId) {
        turnStartAtRef.current = Date.now();
        turnClockRoundRef.current = loop.roundId;
      }
    }
    setElapsedSec(0);
    const timer = setInterval(() => {
      setElapsedSec(Math.max(0, Math.floor((Date.now() - turnStartAtRef.current) / 1000)));
    }, 500);
    return () => clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOutputPhase, loop.roundId]);

  // Inner thinking box is a two-line window (`.voice-bar-thinking-body`) that
  // follows its own newest lines — never yanks the outer panel away from the
  // user's reading position.
  useEffect(() => {
    const el = thinkingBodyRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [process?.reasoning, showExpanded]);

  // Outer panel follows new tool/answer rows only when already near bottom.
  useEffect(() => {
    const el = scrollRef.current;
    if (!el || !showExpanded) return;
    const nearBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 120;
    if (nearBottom) el.scrollTop = el.scrollHeight;
  }, [showExpanded, process?.answer, process?.toolCalls.length]);

  // Tool rows live in their own six-row window (`.voice-bar-tools`): pin its
  // scroll to the newest row so an arriving call slides the list up and the
  // oldest row fades out through the top mask.
  useEffect(() => {
    const el = toolsRef.current;
    if (!el || !showExpanded) return;
    el.scrollTop = el.scrollHeight;
  }, [showExpanded, process?.toolCalls.length]);

  useLayoutEffect(() => {
    const root = document.documentElement;
    root.setAttribute("data-voice-bar", "true");
    root.removeAttribute("data-vibrancy");
    root.removeAttribute("data-glass-fallback");

    let cancelled = false;
    void enterVoiceBar(currentGlassEffect(), root.getAttribute("data-theme") === "dark")
      .catch((err) => {
        if (!cancelled) setLocalError(String(err));
      })
      .finally(() => {
        if (cancelled) return;
        // Fresh main window is focused now; give WebView2 a beat before Win+H.
        later(() => {
          if (cancelled || closingRef.current) return;
          void restartDictationForRound(loopRef.current.roundId, true, false);
        }, 220);
      });

    return () => {
      cancelled = true;
      clearLater();
      watcherRef.current?.dispose();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const el = barRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    let lastSent = -1;
    const sync = () => {
      const h = Math.ceil(el.getBoundingClientRect().height);
      if (h <= 0 || h === lastSent) return;
      lastSent = h;
      void resizeVoiceBar(h).catch(() => {});
    };
    const observer = new ResizeObserver(sync);
    observer.observe(el);
    sync();
    return () => observer.disconnect();
  }, []);

  const exitAndRestore = async () => {
    if (closingRef.current) return;
    closingRef.current = true;
    clearLater();
    watcherRef.current?.lock();
    setBargeInArmed(false);
    try {
      await runVoiceOp(() => stopVoiceDictation()).catch(() => {});
      dictationOnRef.current = false;
      textareaRef.current?.blur();
      const kind = await exitVoiceBar().catch(() => null);
      document.documentElement.removeAttribute("data-voice-bar");
      settleVibrancyAttr(kind);
      onClose();
    } catch {
      document.documentElement.removeAttribute("data-voice-bar");
      onClose();
    }
  };
  const exitRef = useRef(exitAndRestore);
  exitRef.current = exitAndRestore;

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        void exitRef.current();
        return;
      }
      const chord = micShortcutRef.current;
      if (!chord || event.repeat || event.isComposing) return;
      if (!matchesShortcut(event, chord)) return;
      event.preventDefault();
      event.stopPropagation();
      applyTransitionRef.current({
        type: "mic-toggle",
        text: textareaRef.current?.value ?? "",
      });
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, []);

  const handleTranscriptChange = (value: string) => {
    setInputText(value);
    const phase = loopRef.current.phase;
    if (phase === "listening") {
      watcherRef.current?.update(value, composingRef.current);
      return;
    }
    // Model output: every new transcript restarts the 2 s settle timer; the
    // watcher callback decides whether >1 token arrived (`isBargeInWorthy`).
    if ((phase === "thinking" || phase === "responding") && bargeInArmedRef.current) {
      watcherRef.current?.update(value, composingRef.current);
    }
  };

  useEffect(() => {
    let alive = true;
    getConfig()
      .then((cfg) => {
        if (!alive) return;
        engineRef.current = cfg.voice_input?.engine ?? "local";
        setMicShortcut(parseShortcut(cfg.voice_input?.toggle_shortcut ?? DEFAULT_MIC_SHORTCUT));
        applyTransitionRef.current({
          type: "sync-continuous",
          value: cfg.voice_input?.continuous !== false,
        });
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Local engine (crate::asr): the transcript arrives as events instead of
  // the OS typing into the focused textarea — write it in the way a keystroke
  // would. `asr-text` carries the whole round transcript (committed segments
  // plus interim text), so the value is replaced, not appended. Events that
  // land after a submit are dropped unless the round is listening or armed
  // for barge-in.
  useEffect(() => {
    let cancelled = false;
    let unlistenText: UnlistenFn | undefined;
    let unlistenState: UnlistenFn | undefined;
    let unlistenError: UnlistenFn | undefined;
    void onAsrText((payload) => {
      if (cancelled || closingRef.current || loopRef.current.micOff) return;
      const phase = loopRef.current.phase;
      const listening = phase === "listening";
      if (!listening) {
        // Barge-in window: keep writing the transcript (interim included) into
        // the field — the 2 s pause watcher decides whether it settles into
        // new information (`isBargeInWorthy`: >1 speech token).
        const armed =
          (phase === "thinking" || phase === "responding") && bargeInArmedRef.current;
        if (!armed || meaningfulCharCount(payload.text) === 0) return;
      }
      const el = textareaRef.current;
      if (!el) return;
      const nextValue = dictationBaseRef.current + payload.text;
      el.value = nextValue;
      autoSizeTextarea(el);
      handleTranscriptChange(nextValue);
    }).then((fn) => {
      if (cancelled) fn();
      else unlistenText = fn;
    });
    void onAsrState((payload) => {
      if (cancelled || closingRef.current) return;
      setAsrInitializing(payload.state === "initializing");
    }).then((fn) => {
      if (cancelled) fn();
      else unlistenState = fn;
    });
    void onAsrError((payload) => {
      if (cancelled || closingRef.current) return;
      setAsrInitializing(false);
      setLocalError(payload.message);
    }).then((fn) => {
      if (cancelled) fn();
      else unlistenError = fn;
    });
    return () => {
      cancelled = true;
      unlistenText?.();
      unlistenState?.();
      unlistenError?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const micShortcutLabel = micShortcut ? formatShortcut(micShortcut) : null;
  const activeTool = process?.toolCalls.some(
    (tc) => tc.status === "running" || tc.status === "queued" || tc.status === "waiting",
  );
  const modelInitializing = isModelInitializing(loop.phase, asrInitializing);
  const statusLabel = modelInitializing
    ? t("voiceInput.initializing")
    : loop.phase === "listening"
      ? dictationUiOn
        ? t("voiceInput.listening")
        : t("voiceInput.startingDictation")
      : loop.phase === "paused"
        ? loop.micOff
          ? t("voiceInput.micOff")
          : t("voiceInput.paused")
        : loop.phase === "responding"
          ? `${t("voiceInput.answering")} · ${elapsedSec}s`
          : activeTool
            ? `${t("voiceInput.toolRunning")} · ${elapsedSec}s`
            : `${t("voiceInput.thinking")} · ${elapsedSec}s`;

  const stage = thinkingStageForElapsed(elapsedSec);
  const stageHint =
    stage === "connecting"
      ? t("voiceInput.stageConnect")
      : stage === "planning"
        ? t("voiceInput.stagePlan")
        : t("voiceInput.stageDeep");

  const waveAction = isOutputPhase
    ? t("voiceInput.stopGenerating")
    : loop.phase === "listening"
      ? inputText.trim()
        ? t("voiceInput.sendNow")
        : t("voiceInput.pauseListening")
      : inputText.trim()
        ? t("voiceInput.sendNow")
        : t("voiceInput.resumeListening");

  const waveListeningStyle = loop.phase === "listening" || loop.phase === "paused";
  const textareaPlaceholder = isOutputPhase
    ? loop.micOff
      ? micShortcutLabel
        ? t("voiceInput.micOffBargeInPlaceholder", { shortcut: micShortcutLabel })
        : t("voiceInput.micOff")
      : t("voiceInput.bargeInPlaceholder")
    : loop.phase === "paused"
      ? loop.micOff && micShortcutLabel
        ? t("voiceInput.micOffPlaceholder", { shortcut: micShortcutLabel })
        : t("voiceInput.pausedPlaceholder")
      : t("voiceInput.placeholder");

  return (
    <section
      ref={barRef}
      className={`voice-bar${showExpanded ? " is-expanded" : ""}${loop.phase === "listening" ? " is-listening" : ""}${isOutputPhase ? " is-working" : ""}`}
      aria-label={t("voiceInput.entry")}
    >
      <div className="voice-bar-row" data-tauri-drag-region>
        <button
          type="button"
          className="voice-bar-face rabbit-hop"
          onClick={() => void exitAndRestore()}
          title={t("voiceInput.restoreWindow")}
          aria-label={t("voiceInput.restoreWindow")}
        >
          <RabbitFace viewBox="11 11 42 42" sculpted />
        </button>

        <div className="voice-bar-center">
          {loop.submittedText && loop.phase !== "listening" ? (
            <div className="voice-bar-prompt is-compact" title={loop.submittedText}>
              {loop.submittedText}
            </div>
          ) : null}
          <textarea
            ref={textareaRef}
            className={`voice-bar-textarea${isOutputPhase ? " is-barge-in" : ""}`}
            rows={1}
            placeholder={textareaPlaceholder}
            aria-label={t("voiceInput.placeholder")}
            onChange={(event) => {
              autoSizeTextarea(event.currentTarget);
              handleTranscriptChange(event.currentTarget.value);
            }}
            onCompositionStart={() => {
              composingRef.current = true;
            }}
            onCompositionEnd={(event) => {
              composingRef.current = false;
              handleTranscriptChange(event.currentTarget.value);
            }}
            onKeyDown={(event) => {
              if (
                event.key === "Enter" &&
                !event.shiftKey &&
                !event.nativeEvent.isComposing
              ) {
                event.preventDefault();
                applyTransitionRef.current({
                  type: "enter-press",
                  text: textareaRef.current?.value ?? "",
                });
              }
            }}
          />
          <div className={`voice-bar-status${dictationUiOn && !isOutputPhase && !modelInitializing ? " is-live" : ""}`} role="status">
            {(isOutputPhase || modelInitializing) && (
              <FontAwesomeIcon icon={faSpinner} spin aria-hidden="true" />
            )}
            <span>{statusLabel}</span>
            {isOutputPhase && bargeInReady && !loop.micOff && (
              <span className="voice-bar-barge-badge">{t("voiceInput.speakToAdd")}</span>
            )}
            {isOutputPhase && loop.micOff && (
              <span className="voice-bar-barge-badge is-mic-off">{t("voiceInput.micOff")}</span>
            )}
          </div>
        </div>

        <button
          type="button"
          className={`voice-bar-wave${waveListeningStyle && loop.phase === "listening" ? " is-listening" : ""}${isOutputPhase ? " is-stopping" : ""}`}
          onClick={() =>
            applyTransitionRef.current({
              type: "wave-click",
              text: textareaRef.current?.value ?? "",
            })
          }
          title={waveAction}
          aria-label={waveAction}
        >
          <svg viewBox="0 0 32 32" aria-hidden="true">
            {isOutputPhase ? (
              <rect className="voice-wave-stop" x="11.5" y="11.5" width="9" height="9" rx="1.5" />
            ) : (
              <path
                className="voice-wave-line"
                d="M 8.5 16.5 C 10.5 16.5, 11 12.5, 13 12.5 S 16.5 19.5, 19 19.5 S 21.5 15, 23.5 15"
              />
            )}
          </svg>
        </button>
        <span className="voice-bar-loading-line" aria-hidden="true" />
      </div>

      {showExpanded && (
        <div className="voice-bar-process-wrap">
          <div className="voice-bar-process" ref={scrollRef}>
            {visibleInjections.length > 0 && (
              <div className="voice-bar-injections">
                <div className="voice-bar-step-label">{t("app.injections.title")}</div>
                {visibleInjections.map(({ item, pending }) => (
                  <div className="voice-bar-injection" key={item.id} title={item.text}>
                    <span className="voice-bar-injection-text">{item.text}</span>
                    {pending && (
                      <span className="voice-bar-injection-state">
                        {t("app.injections.queued")}
                      </span>
                    )}
                  </div>
                ))}
              </div>
            )}
            <div className="voice-bar-thinking">
              <div className="voice-bar-thinking-head">
                <span>{t("voiceInput.thinkingLabel")}</span>
                {isOutputPhase && <span className="voice-bar-live-dot" aria-hidden="true" />}
              </div>
              <div className="voice-bar-thinking-body" ref={thinkingBodyRef}>
                {process?.reasoning ? (
                  process.reasoning
                ) : (
                  <span className="voice-bar-thinking-waiting">
                    {isOutputPhase && (
                      <span className="voice-bar-thinking-dots" aria-hidden="true">
                        <i />
                        <i />
                        <i />
                      </span>
                    )}
                    <span>{stageHint}</span>
                  </span>
                )}
              </div>
            </div>

            {process && process.toolCalls.length > 0 && (
              <div
                className={`voice-bar-tools${
                  process.toolCalls.length > MAX_VOICE_TOOL_ROWS ? " has-overflow" : ""
                }`}
                ref={toolsRef}
              >
                <div className="voice-bar-tools-track">
                  {process.toolCalls.map((tc, index) => (
                    <div
                      className={`voice-bar-tool is-${tc.status}`}
                      key={tc.task_id || `stub-${index}`}
                      title={tc.description}
                    >
                      <span className="voice-bar-tool-dot" aria-hidden="true" />
                      <span className="voice-bar-tool-name">
                        {tc.tool || tc.agent_name || tc.description}
                      </span>
                      <span className="voice-bar-tool-summary">{tc.description}</span>
                    </div>
                  ))}
                </div>
              </div>
            )}

            {process?.answer && (
              <p className="voice-bar-answer">{process.answer}</p>
            )}
            {process?.error && <p className="voice-bar-inline-error">{process.error}</p>}
            {!process?.answer && loop.phase === "paused" && noticeText && (
              <p className="voice-bar-inline-error">{noticeText}</p>
            )}
          </div>
          <div className="voice-bar-footer">
            <span>
              {t("voiceInput.hintEsc")}
              {micShortcutLabel
                ? ` · ${t("voiceInput.hintMic", { shortcut: micShortcutLabel })}`
                : ""}
            </span>
            <div className="voice-bar-footer-actions">
              <button
                type="button"
                className={loop.continuous ? "is-on" : ""}
                onClick={toggleContinuous}
              >
                {loop.continuous
                  ? t("voiceInput.continuousOn")
                  : t("voiceInput.continuousOff")}
              </button>
              {loop.phase === "paused" && (
                <button
                  type="button"
                  className="is-on"
                  onClick={() =>
                    applyTransitionRef.current({
                      type: "wave-click",
                      text: textareaRef.current?.value ?? "",
                    })
                  }
                >
                  {t("voiceInput.resumeListening")}
                </button>
              )}
            </div>
          </div>
        </div>
      )}

      {localError && (
        <p className="voice-bar-inline-error" role="alert">
          {localError}
        </p>
      )}
    </section>
  );
}
