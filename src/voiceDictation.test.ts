import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  DictationPauseWatcher,
  VOICE_BARGE_IN_START_DELAY_MS,
  VOICE_CONTINUOUS_RESTART_DELAY_MS,
  VOICE_PAUSE_MS,
  extractLatestTurnProcess,
  initialVoiceLoopState,
  isBargeInWorthy,
  meaningfulCharCount,
  messagePlainText,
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

  it("supports voice barge-in during output without clearing the spoken interruption", () => {
    const base = { ...initialVoiceLoopState(), phase: "thinking" as const, submittedText: "旧问题" };
    const barge = transitionVoiceLoop(base, { type: "barge-in-speech" });
    expect(barge.state.phase).toBe("listening");
    expect(barge.state.roundId).toBe(base.roundId + 1);
    expect(barge.effects).toEqual([
      { type: "interrupt-turn" },
      { type: "arm-after-barge-in" },
    ]);

    // A late turn-finished from the interrupted answer must not auto-restart
    // over the in-progress listening round.
    const lateDone = transitionVoiceLoop(barge.state, { type: "turn-finished" });
    expect(lateDone.state).toBe(barge.state);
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

    // Re-enabling continuous from paused-after-answer stays paused until wave
    // or resume (has a prompt on screen), while pause-from-listening resumes.
    const listeningPaused = transitionVoiceLoop(initialVoiceLoopState(), {
      type: "wave-click",
      text: "",
    });
    expect(listeningPaused.state.phase).toBe("paused");
    expect(listeningPaused.state.continuous).toBe(false);
    expect(listeningPaused.effects).toEqual([{ type: "stop-dictation" }]);

    const resumed = transitionVoiceLoop(listeningPaused.state, {
      type: "wave-click",
      text: "",
    });
    expect(resumed.state.phase).toBe("listening");
    expect(resumed.state.continuous).toBe(true);
    expect(resumed.effects[0]?.type).toBe("restart-dictation");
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

  it("needs three speech characters for an interim barge-in, one for a finished segment", () => {
    expect(isBargeInWorthy("嗯", false)).toBe(false);
    expect(isBargeInWorthy("嗯。", false)).toBe(false);
    expect(isBargeInWorthy("等一下", false)).toBe(true);
    expect(isBargeInWorthy("停", true)).toBe(true);
    expect(isBargeInWorthy("。。。", true)).toBe(false);
  });
});
