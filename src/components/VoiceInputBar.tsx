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
  downloadTtsModel,
  getConfig,
  onSpeechEnvProgress,
  onTtsModelProgress,
  onTtsState,
  saveConfig,
  ttsCancel,
  ttsSpeak,
  ttsStatus,
} from "../api";
import { patchConfigSave } from "../configSave";
import { TtsSpeechQueue } from "../utils/ttsPlayer";
import { flushSpeechTail, takeCompleteSentences } from "../utils/ttsText";
import { FontAwesomeIcon, faSpinner } from "../icons";
import { useI18n } from "../i18n";
import type { Message } from "../types";
import { currentGlassEffect } from "../utils/theme";
import {
  DictationPauseWatcher,
  VOICE_BARGE_IN_ARM_DELAY_MS,
  VOICE_BARGE_IN_SETTLE_MS,
  VOICE_DICTATION_TOGGLE_GAP_MS,
  VOICE_TURN_START_GRACE_MS,
  extractLatestTurnProcess,
  initialVoiceLoopState,
  isBargeInWorthy,
  isModelInitializing,
  meaningfulCharCount,
  thinkingStageForElapsed,
  transitionVoiceLoop,
  type VoiceEffect,
  type VoiceLoopEvent,
  type VoiceLoopState,
} from "../utils/voiceDictation";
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
 * multi-turn listening, live thinking output with a ticking clock, and both
 * voice and manual interruption of the answer.
 */
export function VoiceInputBar({
  messages,
  streaming,
  noticeText,
  onSendUser,
  onInterrupt,
  onInterruptAndSend,
  onClose,
}: {
  messages: Message[];
  streaming: boolean;
  noticeText?: string | null;
  onSendUser: (text: string) => void | Promise<void>;
  onInterrupt: () => Promise<void> | void;
  onInterruptAndSend: (text: string) => Promise<void> | void;
  onClose: () => void;
}) {
  const { t } = useI18n();
  const [loop, setLoop] = useState<VoiceLoopState>(() => initialVoiceLoopState());
  const [dictationUiOn, setDictationUiOn] = useState(false);
  const [bargeInReady, setBargeInReady] = useState(false);
  const [inputText, setInputText] = useState("");
  const [elapsedSec, setElapsedSec] = useState(0);
  const [localError, setLocalError] = useState<string | null>(null);
  const [autoSpeak, setAutoSpeak] = useState(false);
  const [ttsProgressText, setTtsProgressText] = useState<string | null>(null);
  const [asrInitializing, setAsrInitializing] = useState(false);
  const [ttsInitializing, setTtsInitializing] = useState(false);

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
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const timersRef = useRef<Set<ReturnType<typeof setTimeout>>>(new Set());
  const sawStreamingRef = useRef(false);
  const turnClockRoundRef = useRef<number>(-1);
  const turnStartAtRef = useRef<number>(Date.now());
  const watcherRef = useRef<DictationPauseWatcher | null>(null);
  const autoSpeakRef = useRef(false);
  const voiceRef = useRef("Junhao");
  const cpuThreadsRef = useRef(4);
  const ttsQueueRef = useRef<TtsSpeechQueue | null>(null);
  const speechCursorRef = useRef(0);
  const speechHadAnyRef = useRef(false);
  const ttsSetupRunningRef = useRef(false);
  const applyTransitionRef = useRef<(event: VoiceLoopEvent) => void>(() => {});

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
      // with no newer transcript, counts as new information — interrupt the
      // turn and submit it as the next prompt.
      if ((phase === "thinking" || phase === "responding") && bargeInArmedRef.current) {
        if (isBargeInWorthy(text)) {
          applyTransitionRef.current({ type: "wave-click", text });
        } else {
          // A one-token blip is not new information; let later words re-arm.
          watcherRef.current?.reset();
        }
      }
    }, VOICE_BARGE_IN_SETTLE_MS);
  }

  const process = useMemo(() => extractLatestTurnProcess(messages), [messages]);
  const isOutputPhase = loop.phase === "thinking" || loop.phase === "responding";
  const isSpeaking = loop.phase === "speaking";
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
    const startPhase = loopRef.current.phase;
    if ((startPhase === "thinking" || startPhase === "responding") && autoSpeakRef.current) {
      // 语音播报开着：回答期间保持关麦，外放的声音不会被麦克风收进 ASR。
      setBargeInArmed(false);
      return;
    }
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
      watcherRef.current?.reset();
    }
    focusDictationField();

    // Only send `Win+H` off when we believe it is on — blind toggles would
    // invert the OS dictation state.
    if (dictationOnRef.current || freshSession) {
      if (dictationOnRef.current) {
        try {
          await stopVoiceDictation();
        } catch {
          /* best effort */
        }
        markDictationState(false);
        if (freshSession) {
          await sleep(VOICE_DICTATION_TOGGLE_GAP_MS);
        }
      }
    }

    if (closingRef.current || roundId !== loopRef.current.roundId) return;
    try {
      await startVoiceDictation();
    } catch (err) {
      markDictationState(false);
      if (roundId === loopRef.current.roundId) setLocalError(String(err));
      return;
    }
    if (closingRef.current || roundId !== loopRef.current.roundId) return;

    markDictationState(true);
    setLocalError(null);
    const nowPhase = loopRef.current.phase;
    if (nowPhase === "thinking" || nowPhase === "responding") {
      // Barge-in window during model output: give OS voice typing a moment
      // to open and drop any residual tail before listening for interruption.
      setBargeInArmed(false);
      later(() => {
        if (closingRef.current || roundId !== loopRef.current.roundId) return;
        if (autoSpeakRef.current) return;
        const p = loopRef.current.phase;
        if (p === "thinking" || p === "responding") setBargeInArmed(true);
      }, VOICE_BARGE_IN_ARM_DELAY_MS);
    } else {
      setBargeInArmed(false);
      watcherRef.current?.reset();
    }
  };

  const stopSpeechNow = () => {
    ttsQueueRef.current?.stop();
    void ttsCancel().catch(() => {});
  };

  const getSpeechQueue = () => {
    if (!ttsQueueRef.current) {
      ttsQueueRef.current = new TtsSpeechQueue({
        synthesize: (text) => ttsSpeak(text, voiceRef.current, cpuThreadsRef.current),
        onIdle: () => {
          if (!closingRef.current) applyTransitionRef.current({ type: "speech-finished" });
        },
        onError: (message) => {
          if (!closingRef.current) setTtsInitializing(false);
          if (!closingRef.current && (autoSpeakRef.current || loopRef.current.phase === "speaking")) {
            setLocalError(message);
          }
        },
      });
    }
    return ttsQueueRef.current;
  };

  const feedSpeech = (final: boolean): boolean => {
    if (!autoSpeakRef.current) return false;
    const answer = process?.answer ?? "";
    const pending = answer.slice(speechCursorRef.current);
    let chunks: string[];
    if (final) {
      chunks = flushSpeechTail(pending);
      speechCursorRef.current = answer.length;
    } else {
      const step = takeCompleteSentences(pending);
      chunks = step.sentences;
      speechCursorRef.current += step.consumedChars;
    }
    const queue = getSpeechQueue();
    for (const chunk of chunks) {
      queue.push(chunk);
      speechHadAnyRef.current = true;
    }
    return speechHadAnyRef.current || queue.hasPending();
  };

  const replayLastAnswer = () => {
    const raw = process?.answer ?? "";
    if (!raw.trim()) return;
    const chunks = flushSpeechTail(raw);
    if (chunks.length === 0) return;
    const queue = getSpeechQueue();
    queue.stop();
    void ttsCancel().catch(() => {});
    for (const chunk of chunks) queue.push(chunk);
  };

  const startTtsModelSetup = () => {
    if (ttsSetupRunningRef.current) return;
    ttsSetupRunningRef.current = true;
    setTtsProgressText(t("voiceInput.ttsSetupProgress", { message: "…" }));
    void downloadTtsModel()
      .then(() => {
        if (closingRef.current) return;
        setTtsProgressText(null);
        // Speak whatever is already on screen once the pack is ready.
        if (autoSpeakRef.current && (loopRef.current.phase === "thinking" || loopRef.current.phase === "responding")) {
          feedSpeech(false);
        }
      })
      .catch((err) => {
        if (closingRef.current) return;
        setTtsProgressText(null);
        setLocalError(String(err));
        autoSpeakRef.current = false;
        setAutoSpeak(false);
      })
      .finally(() => {
        ttsSetupRunningRef.current = false;
      });
  };

  const toggleAutoSpeak = () => {
    const next = !autoSpeakRef.current;
    autoSpeakRef.current = next;
    setAutoSpeak(next);
    if (!next) {
      stopSpeechNow();
      if (loopRef.current.phase === "speaking") {
        applyTransitionRef.current({ type: "speech-finished" });
      }
    } else {
      setLocalError(null);
      // 语音播报打开：若此刻正处在回答期的 barge-in 听写，先关麦——TTS 外放
      // 会被麦克风收进去。
      if (
        (loopRef.current.phase === "thinking" || loopRef.current.phase === "responding") &&
        dictationOnRef.current
      ) {
        watcherRef.current?.lock();
        setBargeInArmed(false);
        void stopVoiceDictation().catch(() => {});
        markDictationState(false);
      }
      void ttsStatus()
        .then((st) => {
          if (!st.installed) startTtsModelSetup();
          else if (loopRef.current.phase === "thinking" || loopRef.current.phase === "responding") {
            feedSpeech(false);
          }
        })
        .catch(() => startTtsModelSetup());
    }
    void (async () => {
      try {
        const persisted = await getConfig();
        const owned = {
          voice_tts: {
            ...(persisted.voice_tts ?? {}),
            auto_speak: next,
            voice: voiceRef.current,
            cpu_threads: cpuThreadsRef.current,
          },
        };
        await saveConfig(patchConfigSave(owned, persisted));
      } catch {
        /* in-memory toggle still applies for this session */
      }
    })();
  };

  const toggleContinuous = () => {
    const next = !loopRef.current.continuous;
    applyTransitionRef.current({ type: "set-continuous", value: next });
    // Mirror `toggleAutoSpeak`: write the footer switch back to the Settings
    // field so the checkbox and the capsule never disagree.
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
            await stopVoiceDictation();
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
          try {
            await stopVoiceDictation();
          } catch {
            /* keep sending text */
          }
          markDictationState(false);
          textareaRef.current?.blur();
          await onSendUserRef.current(effect.text);
          break;
        }

        case "interrupt-and-submit": {
          watcherRef.current?.lock();
          setBargeInArmed(false);
          setTextareaValue("");
          try {
            await stopVoiceDictation();
          } catch {
            /* keep sending */
          }
          markDictationState(false);
          if (roundId === loopRef.current.roundId || closingRef.current === false) {
            await Promise.resolve(onInterruptAndSendRef.current(effect.text)).catch(() => {});
          }
          break;
        }

        case "schedule-barge-in": {
          // 语音播报开着时外放会进 ASR：回答期间不再重新开麦做语音打断，
          // 打断改用停止方块 / 文字，播完由 `speech-finished` 恢复聆听。
          if (autoSpeakRef.current) break;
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
  const onInterruptAndSendRef = useRef(onInterruptAndSend);
  onInterruptAndSendRef.current = onInterruptAndSend;

  const applyTransition = (event: VoiceLoopEvent) => {
    if (closingRef.current) return;
    const prev = loopRef.current;
    const nextEvent = event.type === "turn-finished" ? { ...event, hasSpeech: feedSpeech(true) } : event;
    const result = transitionVoiceLoop(prev, nextEvent);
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
    if (next.roundId !== prev.roundId || (next.phase === "thinking" && prev.phase !== "thinking")) {
      stopSpeechNow();
      speechCursorRef.current = 0;
      speechHadAnyRef.current = false;
    }
    loopRef.current = next;
    setLoop(next);
    void runEffects(result.effects, next.roundId);
    if (next.phase === "speaking" && prev.phase !== "speaking") {
      const queue = ttsQueueRef.current;
      if (!queue || !queue.hasPending()) {
        later(() => applyTransitionRef.current({ type: "speech-finished" }), 60);
      }
    }
  };
  applyTransitionRef.current = applyTransition;

  // Feed closed sentences to TTS as tokens stream (first sentence synthesizes
  // while the rest of the answer is still generating).
  useEffect(() => {
    if (!autoSpeak) return;
    if (loop.phase !== "thinking" && loop.phase !== "responding") return;
    feedSpeech(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [process?.answer, autoSpeak, loop.phase]);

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
      ttsQueueRef.current?.dispose();
      ttsQueueRef.current = null;
      void ttsCancel().catch(() => {});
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
    stopSpeechNow();
    try {
      await stopVoiceDictation().catch(() => {});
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
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      event.stopImmediatePropagation();
      void exitRef.current();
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
        const vt = cfg.voice_tts;
        const enabled = vt?.auto_speak ?? false;
        voiceRef.current = vt?.voice || "Junhao";
        cpuThreadsRef.current = vt?.cpu_threads ?? 4;
        autoSpeakRef.current = enabled;
        setAutoSpeak(enabled);
        applyTransitionRef.current({
          type: "sync-continuous",
          value: cfg.voice_input?.continuous !== false,
        });
      })
      .catch(() => {});
    const unlistenModel = onTtsModelProgress((p) => {
      if (closingRef.current || !ttsSetupRunningRef.current) return;
      const pct = p.total > 0 ? Math.min(100, Math.round((p.downloaded / p.total) * 100)) : 0;
      setTtsProgressText(t("voiceInput.ttsSetupProgress", { message: `${p.index + 1}/${p.count} ${pct}%` }));
    });
    const unlistenEnv = onSpeechEnvProgress((p) => {
      if (closingRef.current || !ttsSetupRunningRef.current) return;
      setTtsProgressText(t("voiceInput.ttsSetupProgress", { message: p.message }));
    });
    const unlistenTtsState = onTtsState((p) => {
      if (closingRef.current) return;
      setTtsInitializing(p.state === "loading");
    });
    return () => {
      alive = false;
      unlistenModel.then((fn) => fn()).catch(() => {});
      unlistenEnv.then((fn) => fn()).catch(() => {});
      unlistenTtsState.then((fn) => fn()).catch(() => {});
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
      if (cancelled || closingRef.current) return;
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
      el.value = payload.text;
      autoSizeTextarea(el);
      handleTranscriptChange(payload.text);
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

  const activeTool = process?.toolCalls.some(
    (tc) => tc.status === "running" || tc.status === "queued" || tc.status === "waiting",
  );
  const modelInitializing = isModelInitializing(loop.phase, asrInitializing, ttsInitializing);
  const statusLabel = modelInitializing
    ? t("voiceInput.initializing")
    : loop.phase === "listening"
      ? dictationUiOn
        ? t("voiceInput.listening")
        : t("voiceInput.startingDictation")
      : loop.phase === "paused"
        ? t("voiceInput.paused")
        : loop.phase === "speaking"
          ? t("voiceInput.speaking")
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

  const waveAction =
    loop.phase === "listening"
      ? inputText.trim()
        ? t("voiceInput.sendNow")
        : t("voiceInput.pauseListening")
      : loop.phase === "paused"
        ? inputText.trim()
          ? t("voiceInput.sendNow")
          : t("voiceInput.resumeListening")
        : loop.phase === "speaking"
          ? t("voiceInput.stopSpeaking")
        : inputText.trim()
          ? t("voiceInput.interruptSend")
          : t("voiceInput.interruptListen");

  const waveListeningStyle = loop.phase === "listening" || loop.phase === "paused";

  return (
    <section
      ref={barRef}
      className={`voice-bar${showExpanded ? " is-expanded" : ""}`}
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
            placeholder={
              isSpeaking
                ? t("voiceInput.speakingPlaceholder")
                : isOutputPhase
                ? t("voiceInput.bargeInPlaceholder")
                : loop.phase === "paused"
                  ? t("voiceInput.pausedPlaceholder")
                  : t("voiceInput.placeholder")
            }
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
            {isOutputPhase && bargeInReady && (
              <span className="voice-bar-barge-badge">{t("voiceInput.speakToInterrupt")}</span>
            )}
          </div>
        </div>

        <button
          type="button"
          className={`voice-bar-wave${waveListeningStyle && loop.phase === "listening" ? " is-listening" : ""}${isOutputPhase || isSpeaking ? " is-stopping" : ""}`}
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
            <circle className="voice-wave-ring" cx="16" cy="16" r="13.5" />
            {isOutputPhase || isSpeaking ? (
              <rect className="voice-wave-stop" x="11.5" y="11.5" width="9" height="9" rx="1.5" />
            ) : (
              <path
                className="voice-wave-line"
                d="M 8.5 16.5 C 10.5 16.5, 11 12.5, 13 12.5 S 16.5 19.5, 19 19.5 S 21.5 15, 23.5 15"
              />
            )}
          </svg>
        </button>
      </div>

      {showExpanded && (
        <div className="voice-bar-process-wrap">
          <div className="voice-bar-process" ref={scrollRef}>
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
              <div className="voice-bar-tools">
                {process.toolCalls.map((tc) => (
                  <div
                    className={`voice-bar-tool is-${tc.status}`}
                    key={tc.task_id}
                    title={tc.description}
                  >
                    <span className="voice-bar-tool-dot" aria-hidden="true" />
                    <span className="voice-bar-tool-name">
                      {tc.tool || tc.agent_name || tc.description}
                    </span>
                    <span className="voice-bar-tool-detail">{tc.description}</span>
                  </div>
                ))}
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
            <span>{t("voiceInput.hintEsc")}</span>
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
              <button
                type="button"
                className={autoSpeak ? "is-on" : ""}
                onClick={toggleAutoSpeak}
              >
                {autoSpeak ? t("voiceInput.speakOn") : t("voiceInput.speakOff")}
              </button>
              {(loop.phase === "speaking" || loop.phase === "paused") && (process?.answer ?? "").trim() ? (
                <button type="button" onClick={replayLastAnswer}>
                  {t("voiceInput.replay")}
                </button>
              ) : null}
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

      {ttsProgressText && (
        <p className="voice-bar-tts-setup">{ttsProgressText}</p>
      )}

      {localError && (
        <p className="voice-bar-inline-error" role="alert">
          {localError}
        </p>
      )}
    </section>
  );
}
