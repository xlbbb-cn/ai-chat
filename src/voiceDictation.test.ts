import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  DictationPauseWatcher,
  VOICE_BARGE_IN_SETTLE_MS,
  VOICE_BARGE_IN_START_DELAY_MS,
  VOICE_CONTINUOUS_RESTART_DELAY_MS,
  VOICE_PAUSE_MS,
  extractLatestTurnProcess,
  initialVoiceLoopState,
  isBargeInWorthy,
  isModelInitializing,
  meaningfulCharCount,
  messagePlainText,
  shouldCreateNewSessionForVoice,
  thinkingStageForElapsed,
  transitionVoiceLoop,
} from "./utils/voiceDictation";
import type { Message } from "./types";

describe("DictationPauseWatcher", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("fires once after the silence window on non-empty text", () => {
    const onPause = vi.fn();
    const watcher = new DictationPauseWatcher(onPause, VOICE_PAUSE_MS);

    watcher.update("   ");
    vi.advanceTimersByTime(VOICE_PAUSE_MS + 100);
    expect(onPause).not.toHaveBeenCalled();

    watcher.update("你好");
    vi.advanceTimersByTime(1500);
    expect(onPause).not.toHaveBeenCalled();
    watcher.update("你好，世界");
    vi.advanceTimersByTime(VOICE_PAUSE_MS - 1);
    expect(onPause).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(onPause).toHaveBeenCalledTimes(1);

    watcher.update("你好，世界 再见");
    vi.advanceTimersByTime(VOICE_PAUSE_MS * 2);
    expect(onPause).toHaveBeenCalledTimes(1);
  });

  it("waits for IME composition and defaults to a 2s pause window", () => {
    expect(VOICE_PAUSE_MS).toBe(2000);
    const onPause = vi.fn();
    const watcher = new DictationPauseWatcher(onPause);

    watcher.update("ni hao", true);
    vi.advanceTimersByTime(VOICE_PAUSE_MS * 2);
    expect(onPause).not.toHaveBeenCalled();
    watcher.update("你好", false);
    vi.advanceTimersByTime(VOICE_PAUSE_MS);
    expect(onPause).toHaveBeenCalledTimes(1);

    watcher.reset();
    watcher.update("第二句话");
    vi.advanceTimersByTime(VOICE_PAUSE_MS);
    expect(onPause).toHaveBeenCalledTimes(2);
  });
});

describe("voice loop reducer", () => {
  it("runs continuous listen → think → respond → auto-listen rounds with fresh roundIds", () => {
    const s0 = initialVoiceLoopState();
    const submitted = transitionVoiceLoop(s0, { type: "wave-click", text: "  总结一下项目进度  " });
    expect(submitted.state.phase).toBe("thinking");
    expect(submitted.state.roundId).toBe(2);
    expect(submitted.state.submittedText).toBe("总结一下项目进度");
    expect(submitted.effects).toEqual([
      { type: "submit-text", text: "总结一下项目进度" },
      { type: "schedule-barge-in", delayMs: VOICE_BARGE_IN_START_DELAY_MS },
    ]);

    const responding = transitionVoiceLoop(submitted.state, {
      type: "stream-phase",
      hasAnswer: true,
    });
    expect(responding.state.phase).toBe("responding");

    const nextListen = transitionVoiceLoop(responding.state, { type: "turn-finished" });
    expect(nextListen.state.phase).toBe("listening");
    expect(nextListen.state.roundId).toBe(3);
    // The finished turn's prompt stays held so the capsule keeps the result
    // panel on screen until the next submit.
    expect(nextListen.state.submittedText).toBe("总结一下项目进度");
    expect(nextListen.effects).toEqual([
      { type: "restart-dictation", clearInput: true, delayMs: VOICE_CONTINUOUS_RESTART_DELAY_MS },
    ]);
  });

  it("ignores a late turn-finished from an interrupted answer", () => {
    const listening = { ...initialVoiceLoopState(), phase: "listening" as const, roundId: 3 };
    const lateDone = transitionVoiceLoop(listening, { type: "turn-finished" });
    expect(lateDone.state).toBe(listening);
    expect(lateDone.effects).toEqual([]);
  });

  it("supports manual interrupt: wave with text sends immediately, wave empty listens now", () => {
    const out = { ...initialVoiceLoopState(), phase: "responding" as const, submittedText: "刚才问的" };
    const withText = transitionVoiceLoop(out, { type: "wave-click", text: "改成只列三点" });
    expect(withText.state.phase).toBe("thinking");
    expect(withText.state.submittedText).toBe("改成只列三点");
    expect(withText.effects).toEqual([
      { type: "interrupt-and-submit", text: "改成只列三点" },
      { type: "schedule-barge-in", delayMs: VOICE_BARGE_IN_START_DELAY_MS },
    ]);

    const empty = transitionVoiceLoop(out, { type: "wave-click", text: "  " });
    expect(empty.state.phase).toBe("listening");
    expect(empty.state.roundId).toBe(out.roundId + 1);
    expect(empty.effects[0]).toEqual({ type: "interrupt-turn" });
    expect(empty.effects[1]?.type).toBe("restart-dictation");
  });

  it("pauses without discarding the finished answer and resumes cleanly", () => {
    const out = {
      ...initialVoiceLoopState(),
      phase: "responding" as const,
      continuous: true,
      submittedText: "问题",
    };
    const turnedOff = transitionVoiceLoop(out, { type: "set-continuous", value: false });
    expect(turnedOff.state.continuous).toBe(false);
    expect(turnedOff.state.phase).toBe("responding");

    const pausedAfterDone = transitionVoiceLoop(turnedOff.state, { type: "turn-finished" });
    expect(pausedAfterDone.state.phase).toBe("paused");
    expect(pausedAfterDone.state.submittedText).toBe("问题");

    // Pausing by clicking the wave with no text keeps the continuous flag —
    // `continuous` is the Settings mode, only `set-continuous` flips it.
    const listeningPaused = transitionVoiceLoop(initialVoiceLoopState(), {
      type: "wave-click",
      text: "",
    });
    expect(listeningPaused.state.phase).toBe("paused");
    expect(listeningPaused.state.continuous).toBe(true);
    expect(listeningPaused.effects).toEqual([{ type: "stop-dictation" }]);

    const resumed = transitionVoiceLoop(listeningPaused.state, {
      type: "wave-click",
      text: "",
    });
    expect(resumed.state.phase).toBe("listening");
    expect(resumed.state.continuous).toBe(true);
    expect(resumed.effects[0]?.type).toBe("restart-dictation");

    // Re-enabling continuous from paused-after-answer stays paused until the
    // wave resumes (a finished prompt is still on screen).
    const reenabled = transitionVoiceLoop(pausedAfterDone.state, {
      type: "set-continuous",
      value: true,
    });
    expect(reenabled.state.phase).toBe("paused");
    expect(reenabled.state.continuous).toBe(true);
  });

  it("keeps the continuous setting off across every resumed round", () => {
    const off = transitionVoiceLoop(initialVoiceLoopState(), {
      type: "sync-continuous",
      value: false,
    });
    const first = transitionVoiceLoop(off.state, { type: "wave-click", text: "第一问" });
    const answering = transitionVoiceLoop(first.state, { type: "stream-phase", hasAnswer: true });
    const done = transitionVoiceLoop(answering.state, { type: "turn-finished" });
    expect(done.state.phase).toBe("paused");
    expect(done.state.continuous).toBe(false);

    // Continuing the conversation with the wave keeps continuous off.
    const resumed = transitionVoiceLoop(done.state, { type: "wave-click", text: "" });
    expect(resumed.state.phase).toBe("listening");
    expect(resumed.state.continuous).toBe(false);
    expect(resumed.effects[0]?.type).toBe("restart-dictation");

    const second = transitionVoiceLoop(resumed.state, { type: "wave-click", text: "第二问" });
    expect(second.state.phase).toBe("thinking");
    expect(second.state.continuous).toBe(false);

    // TTS path: turn-finished(hasSpeech) → speaking → speech-finished falls
    // back to paused as well instead of auto-listening.
    const spoken = transitionVoiceLoop(second.state, { type: "turn-finished", hasSpeech: true });
    expect(spoken.state.phase).toBe("speaking");
    const afterSpeech = transitionVoiceLoop(spoken.state, { type: "speech-finished" });
    expect(afterSpeech.state.phase).toBe("paused");
    expect(afterSpeech.state.continuous).toBe(false);

    const resumedAgain = transitionVoiceLoop(afterSpeech.state, { type: "wave-click", text: "" });
    expect(resumedAgain.state.phase).toBe("listening");
    expect(resumedAgain.state.continuous).toBe(false);
  });

  it("applies the configured continuous default without the set-continuous pause", () => {
    const off = transitionVoiceLoop(initialVoiceLoopState(), {
      type: "sync-continuous",
      value: false,
    });
    expect(off.state.continuous).toBe(false);
    expect(off.state.phase).toBe("listening");
    expect(off.effects).toEqual([]);
    // Already in sync: the same state object comes back.
    expect(transitionVoiceLoop(off.state, { type: "sync-continuous", value: false }).state).toBe(
      off.state,
    );
    // With continuous off the finished round pauses instead of re-listening.
    const answered = transitionVoiceLoop(
      { ...off.state, phase: "responding", submittedText: "问题" },
      { type: "turn-finished" },
    );
    expect(answered.state.phase).toBe("paused");
    expect(answered.effects).toEqual([{ type: "stop-dictation" }]);
    // The footer `set-continuous` toggle keeps its pause-while-listening behaviour.
    const toggledOff = transitionVoiceLoop(initialVoiceLoopState(), {
      type: "set-continuous",
      value: false,
    });
    expect(toggledOff.state.phase).toBe("paused");
    expect(toggledOff.effects).toEqual([{ type: "stop-dictation" }]);
  });

  it("ignores Enter on empty listening input and handles enter-to-submit / barge-in", () => {
    const s0 = initialVoiceLoopState();
    expect(transitionVoiceLoop(s0, { type: "enter-press", text: " " }).state).toBe(s0);
    const sub = transitionVoiceLoop(s0, { type: "enter-press", text: "直接发送" });
    expect(sub.state.phase).toBe("thinking");
    const thinkingEnter = transitionVoiceLoop(sub.state, { type: "enter-press", text: "补充条件" });
    expect(thinkingEnter.state.phase).toBe("thinking");
    expect(thinkingEnter.state.submittedText).toBe("补充条件");
    expect(thinkingEnter.effects[0]).toEqual({ type: "interrupt-and-submit", text: "补充条件" });
  });

  it("maps elapsed thinking seconds to progressive stage hints", () => {
    expect(thinkingStageForElapsed(0)).toBe("connecting");
    expect(thinkingStageForElapsed(1.9)).toBe("connecting");
    expect(thinkingStageForElapsed(2)).toBe("planning");
    expect(thinkingStageForElapsed(5.9)).toBe("planning");
    expect(thinkingStageForElapsed(6)).toBe("deep");
  });
});

describe("voice turn helpers", () => {
  it("flattens multimodal content into text", () => {
    expect(messagePlainText("纯文本")).toBe("纯文本");
    expect(
      messagePlainText([
        { type: "text", text: "第一段" },
        { type: "image_url", image_url: { url: "data:x" } },
        { type: "text", text: "第二段" },
      ] as never),
    ).toBe("第一段\n第二段");
  });

  it("picks the assistant row after the latest user turn with full reasoning", () => {
    const longReasoning = "思考".repeat(400);
    const messages = [
      { id: "u1", role: "user", content: "旧问题" },
      { id: "a1", role: "assistant", content: "旧答案", tool_calls: [] },
      { id: "u2", role: "user", content: "新指令" },
      {
        id: "a2",
        role: "assistant",
        content: "处理结果",
        reasoning_content: longReasoning,
        tool_calls: [
          { task_id: "t1", agent_name: "", description: "列目录", tool: "run_shell", status: "running" },
        ],
      },
    ] as unknown as Message[];
    const turn = extractLatestTurnProcess(messages);
    expect(turn?.answer).toBe("处理结果");
    expect(turn?.reasoning).toBe(longReasoning);
    expect(turn?.toolCalls[0]?.tool).toBe("run_shell");
    expect(extractLatestTurnProcess([{ id: "u", role: "user", content: "只问未答" }] as Message[])).toBeNull();
  });
});

describe("barge-in noise gate", () => {
  it("counts only letters and digits as speech", () => {
    expect(meaningfulCharCount("")).toBe(0);
    expect(meaningfulCharCount(" 。，… ")).toBe(0);
    expect(meaningfulCharCount("嗯")).toBe(1);
    expect(meaningfulCharCount("你好，world 123")).toBe(10);
  });

  it("needs more than one speech token to count as new information", () => {
    expect(isBargeInWorthy("")).toBe(false);
    expect(isBargeInWorthy("嗯")).toBe(false);
    expect(isBargeInWorthy("嗯。")).toBe(false);
    expect(isBargeInWorthy("。。。")).toBe(false);
    expect(isBargeInWorthy("停")).toBe(false);
    expect(isBargeInWorthy("等一下")).toBe(true);
    expect(isBargeInWorthy("好吧")).toBe(true);
  });

  it("settles on the same 2 s silence window as the pause sender", () => {
    expect(VOICE_BARGE_IN_SETTLE_MS).toBe(2000);
  });
});

describe("voice capsule initialization status", () => {
  it("shows initializing only while the loading model belongs to the current phase", () => {
    expect(isModelInitializing("listening", true, false)).toBe(true);
    expect(isModelInitializing("speaking", false, true)).toBe(true);
    expect(isModelInitializing("listening", false, false)).toBe(false);
    expect(isModelInitializing("speaking", false, false)).toBe(false);
    // A flag set by the other engine must not hide the phase label.
    expect(isModelInitializing("thinking", false, true)).toBe(false);
    expect(isModelInitializing("speaking", true, false)).toBe(false);
  });
});

describe("voice entry session target", () => {
  it("creates a new session on the empty home screen, otherwise reuses current session", () => {
    expect(shouldCreateNewSessionForVoice(0)).toBe(true);
    expect(shouldCreateNewSessionForVoice(1)).toBe(false);
    expect(shouldCreateNewSessionForVoice(25)).toBe(false);
  });
});
