import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  DictationPauseWatcher,
  MAX_VOICE_TOOL_ROWS,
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

  it("stops the answer on a wave click in output — text or empty", () => {
    const out = { ...initialVoiceLoopState(), phase: "responding" as const, submittedText: "刚才问的" };
    const withText = transitionVoiceLoop(out, { type: "wave-click", text: "改成只列三点" });
    expect(withText.state.phase).toBe("listening");
    expect(withText.state.roundId).toBe(out.roundId + 1);
    expect(withText.state.submittedText).toBe("");
    expect(withText.state.continuous).toBe(out.continuous);
    expect(withText.effects[0]).toEqual({ type: "interrupt-turn" });
    expect(withText.effects[1]?.type).toBe("restart-dictation");
    // The field text never turns into a new turn by itself: the button stops.
    expect(withText.effects.some((e) => e.type === "submit-text")).toBe(false);

    const empty = transitionVoiceLoop(out, { type: "wave-click", text: "  " });
    expect(empty.state.phase).toBe("listening");
    expect(empty.state.roundId).toBe(out.roundId + 1);
    expect(empty.effects[0]).toEqual({ type: "interrupt-turn" });
    expect(empty.effects[1]?.type).toBe("restart-dictation");
  });

  it("adds spoken words to the running turn without touching the round", () => {
    const out = {
      ...initialVoiceLoopState(),
      phase: "responding" as const,
      roundId: 3,
      submittedText: "原问题",
    };
    const added = transitionVoiceLoop(out, { type: "inject-input", text: "  再补充一点  " });
    expect(added.state).toBe(out);
    expect(added.effects).toEqual([{ type: "inject-text", text: "再补充一点" }]);

    // Outside the output phases, or with empty words, there is nothing to add.
    expect(transitionVoiceLoop(initialVoiceLoopState(), { type: "inject-input", text: "补充" }).effects).toEqual([]);
    expect(transitionVoiceLoop(out, { type: "inject-input", text: "   " }).effects).toEqual([]);
  });

  it("adopts a turn that was started outside the capsule", () => {
    const listening = { ...initialVoiceLoopState(), roundId: 4 };
    const adopted = transitionVoiceLoop(listening, { type: "external-turn", text: " 追加的问题 " });
    expect(adopted.state.phase).toBe("thinking");
    expect(adopted.state.roundId).toBe(5);
    expect(adopted.state.submittedText).toBe("追加的问题");
    expect(adopted.state.continuous).toBe(listening.continuous);
    expect(adopted.effects).toEqual([
      { type: "schedule-barge-in", delayMs: VOICE_BARGE_IN_START_DELAY_MS },
    ]);

    const paused = { ...listening, phase: "paused" as const };
    expect(transitionVoiceLoop(paused, { type: "external-turn", text: "x" }).state.phase).toBe(
      "thinking"
    );
    const already = { ...listening, phase: "responding" as const, submittedText: "在回答" };
    expect(transitionVoiceLoop(already, { type: "external-turn", text: "x" }).state).toBe(already);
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

    const resumedAgain = transitionVoiceLoop(second.state, { type: "wave-click", text: "" });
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

  it("ignores empty Enter and routes Enter in listening / output correctly", () => {
    const s0 = initialVoiceLoopState();
    expect(transitionVoiceLoop(s0, { type: "enter-press", text: " " }).state).toBe(s0);
    const sub = transitionVoiceLoop(s0, { type: "enter-press", text: "直接发送" });
    expect(sub.state.phase).toBe("thinking");
    const thinkingEnter = transitionVoiceLoop(sub.state, { type: "enter-press", text: "补充条件" });
    expect(thinkingEnter.state).toBe(sub.state);
    expect(thinkingEnter.effects).toEqual([{ type: "inject-text", text: "补充条件" }]);
    // Enter with no text never stops the running answer — the button does.
    expect(transitionVoiceLoop(sub.state, { type: "enter-press", text: " " }).state).toBe(
      sub.state
    );
  });

  it("maps elapsed thinking seconds to progressive stage hints", () => {
    expect(thinkingStageForElapsed(0)).toBe("connecting");
    expect(thinkingStageForElapsed(1.9)).toBe("connecting");
    expect(thinkingStageForElapsed(2)).toBe("planning");
    expect(thinkingStageForElapsed(5.9)).toBe("planning");
    expect(thinkingStageForElapsed(6)).toBe("deep");
  });
});

describe("microphone toggle (capsule shortcut)", () => {
  it("pauses listening without submitting or losing the finished turn", () => {
    const listening = {
      ...initialVoiceLoopState(),
      roundId: 3,
      submittedText: "上一轮回答",
    };
    const muted = transitionVoiceLoop(listening, { type: "mic-toggle" });
    expect(muted.state.micOff).toBe(true);
    expect(muted.state.phase).toBe("paused");
    expect(muted.state.roundId).toBe(4);
    expect(muted.state.submittedText).toBe("上一轮回答");
    expect(muted.effects).toEqual([{ type: "stop-dictation" }]);
  });

  it("reopens dictation from paused without clearing the field", () => {
    const paused = {
      ...initialVoiceLoopState(),
      phase: "paused" as const,
      roundId: 4,
      micOff: true,
      submittedText: "上一轮回答",
    };
    const resumed = transitionVoiceLoop(paused, { type: "mic-toggle" });
    expect(resumed.state.micOff).toBe(false);
    expect(resumed.state.phase).toBe("listening");
    expect(resumed.state.roundId).toBe(5);
    expect(resumed.state.submittedText).toBe("上一轮回答");
    expect(resumed.effects).toEqual([
      { type: "restart-dictation", clearInput: false, delayMs: 0 },
    ]);

    // A wave-paused capsule (micOff false) is the same intent: listen again.
    const wavePaused = { ...paused, micOff: false };
    const resumedAgain = transitionVoiceLoop(wavePaused, { type: "mic-toggle" });
    expect(resumedAgain.state.phase).toBe("listening");
    expect(resumedAgain.state.micOff).toBe(false);
    expect(resumedAgain.effects[0]).toEqual({
      type: "restart-dictation",
      clearInput: false,
      delayMs: 0,
    });
  });

  it("toggles during model output without touching the round or the clock", () => {
    const out = {
      ...initialVoiceLoopState(),
      phase: "responding" as const,
      roundId: 3,
      submittedText: "问题",
    };
    const muted = transitionVoiceLoop(out, { type: "mic-toggle" });
    expect(muted.state.micOff).toBe(true);
    expect(muted.state.phase).toBe("responding");
    expect(muted.state.roundId).toBe(3);
    expect(muted.state.submittedText).toBe("问题");
    expect(muted.effects).toEqual([{ type: "stop-dictation" }]);

    const unmuted = transitionVoiceLoop(muted.state, { type: "mic-toggle" });
    expect(unmuted.state.micOff).toBe(false);
    expect(unmuted.state.phase).toBe("responding");
    expect(unmuted.state.roundId).toBe(3);
    expect(unmuted.effects).toEqual([
      { type: "restart-dictation", clearInput: false, delayMs: 0 },
    ]);
  });

  it("keeps the mic off across submit, outside turns and turn-finished", () => {
    const mutedPaused = {
      ...initialVoiceLoopState(),
      phase: "paused" as const,
      micOff: true,
    };
    const sent = transitionVoiceLoop(mutedPaused, { type: "enter-press", text: "打字的问题" });
    expect(sent.state.phase).toBe("thinking");
    expect(sent.state.micOff).toBe(true);
    expect(sent.effects).toEqual([{ type: "submit-text", text: "打字的问题" }]);

    const finished = transitionVoiceLoop(
      { ...sent.state, phase: "responding" },
      { type: "turn-finished" },
    );
    expect(finished.state.phase).toBe("paused");
    expect(finished.state.micOff).toBe(true);
    expect(finished.effects).toEqual([{ type: "stop-dictation" }]);

    const outside = transitionVoiceLoop(mutedPaused, { type: "external-turn", text: "外部回合" });
    expect(outside.state.phase).toBe("thinking");
    expect(outside.state.micOff).toBe(true);
    expect(outside.effects).toEqual([]);
  });

  it("wave-click in output settles to paused when the mic is muted", () => {
    const out = {
      ...initialVoiceLoopState(),
      phase: "responding" as const,
      roundId: 3,
      micOff: true,
      submittedText: "回答中",
    };
    const stop = transitionVoiceLoop(out, { type: "wave-click", text: "" });
    expect(stop.state.phase).toBe("paused");
    expect(stop.state.micOff).toBe(true);
    expect(stop.state.roundId).toBe(4);
    expect(stop.state.submittedText).toBe("");
    expect(stop.effects).toEqual([{ type: "interrupt-turn" }, { type: "stop-dictation" }]);
  });

  it("does not auto-listen from paused when the mic is muted", () => {
    const paused = {
      ...initialVoiceLoopState(),
      phase: "paused" as const,
      micOff: true,
      continuous: false,
    };
    const enabled = transitionVoiceLoop(paused, { type: "set-continuous", value: true });
    expect(enabled.state.continuous).toBe(true);
    expect(enabled.state.phase).toBe("paused");
    expect(enabled.state.micOff).toBe(true);
    expect(enabled.effects).toEqual([]);
  });

  it("sends the composer text as the turn when the mic closes while listening", () => {
    const listening = { ...initialVoiceLoopState(), roundId: 2 };
    const off = transitionVoiceLoop(listening, {
      type: "mic-toggle",
      text: " 把这句话发出去 ",
    });
    expect(off.state.micOff).toBe(true);
    expect(off.state.phase).toBe("thinking");
    expect(off.state.roundId).toBe(3);
    expect(off.state.submittedText).toBe("把这句话发出去");
    // The mic stays off through the answer: no barge-in round is scheduled.
    expect(off.effects).toEqual([{ type: "submit-text", text: "把这句话发出去" }]);
  });

  it("appends composer text to the running turn when the mic closes during output", () => {
    const out = {
      ...initialVoiceLoopState(),
      phase: "responding" as const,
      roundId: 3,
      submittedText: "问题",
    };
    const off = transitionVoiceLoop(out, { type: "mic-toggle", text: " 再补充一点 " });
    expect(off.state.micOff).toBe(true);
    expect(off.state.phase).toBe("responding");
    expect(off.state.roundId).toBe(3);
    expect(off.state.submittedText).toBe("问题");
    expect(off.effects).toEqual([
      { type: "stop-dictation" },
      { type: "inject-text", text: "再补充一点" },
    ]);

    // Whitespace only: an empty field closes the mic without injecting.
    const blank = transitionVoiceLoop(out, { type: "mic-toggle", text: "   " });
    expect(blank.state.micOff).toBe(true);
    expect(blank.effects).toEqual([{ type: "stop-dictation" }]);
  });

  it("shows six tool rows at once", () => {
    expect(MAX_VOICE_TOOL_ROWS).toBe(6);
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
    expect(turn?.injections).toEqual([]);
    expect(extractLatestTurnProcess([{ id: "u", role: "user", content: "只问未答" }] as Message[])).toBeNull();
  });

  it("surfaces mid-turn additions and drops background results", () => {
    const messages = [
      { id: "u", role: "user", content: "问题" },
      {
        id: "a",
        role: "assistant",
        content: "答案",
        injections: [
          { id: "i1", text: "补充一", created_at_ms: 2 },
          { id: "i2", text: "后台结果", created_at_ms: 1, kind: "background_result" },
        ],
      },
    ] as unknown as Message[];
    const turn = extractLatestTurnProcess(messages);
    expect(turn?.injections.map((item) => item.text)).toEqual(["补充一"]);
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
  it("shows initializing only while the local dictation model loads in listening", () => {
    expect(isModelInitializing("listening", true)).toBe(true);
    expect(isModelInitializing("listening", false)).toBe(false);
    expect(isModelInitializing("thinking", true)).toBe(false);
    expect(isModelInitializing("paused", true)).toBe(false);
  });
});

describe("voice entry session target", () => {
  it("creates a new session on the empty home screen, otherwise reuses current session", () => {
    expect(shouldCreateNewSessionForVoice(0)).toBe(true);
    expect(shouldCreateNewSessionForVoice(1)).toBe(false);
    expect(shouldCreateNewSessionForVoice(25)).toBe(false);
  });
});
