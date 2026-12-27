import { describe, expect, it } from "vitest";
import {
  cleanForSpeech,
  flushSpeechTail,
  hasSpeakableContent,
  takeCompleteSentences,
} from "./utils/ttsText";
import {
  VOICE_CONTINUOUS_RESTART_DELAY_MS,
  initialVoiceLoopState,
  transitionVoiceLoop,
} from "./utils/voiceDictation";

describe("ttsText cleanup", () => {
  it("strips code fences (even unclosed), urls and markdown markers", () => {
    const text = "请看这个方案：\n\n```rust\nfn main() {}\n```\n详见 [文档](https://example.com/a) 或 https://foo.bar。";
    expect(cleanForSpeech(text)).toBe("请看这个方案： 详见 文档 或。");
    expect(cleanForSpeech("**重点** 和 `code_id` 与图片 ![说明](x.png)")).toBe("重点 和 code_id 与图片 说明");
    // Unclosed code fence while streaming must never leak code into speech.
    expect(cleanForSpeech("先跑一下：```python\nimport os\nprint(1)")).toBe("先跑一下：");
  });

  it("detects speakable content and ignores pure code / links", () => {
    expect(hasSpeakableContent("你好。")).toBe(true);
    expect(hasSpeakableContent("```\nconsole.log(1)\n```")).toBe(false);
    expect(hasSpeakableContent("https://example.com")).toBe(false);
    expect(hasSpeakableContent("🙂🎉")).toBe(false);
  });

  it("splits streaming complete sentences and keeps decimals and dots in URLs intact", () => {
    const input = "版本是 3.14 版。第二句来了！还没说完";
    const step = takeCompleteSentences(input);
    expect(step.sentences).toEqual(["版本是 3.14 版。", "第二句来了！"]);
    expect(step.rest).toBe("还没说完");
    expect(input.slice(step.consumedChars)).toBe(step.rest);
  });

  it("skips code inside streamed text and splits overly long chunks", () => {
    const long = "这是一段很长的话，用来验证超长句子会被按逗号拆成多段，方便边生成边播报，避免第一句等太久。接着下一句。";
    const step = takeCompleteSentences(long, 40);
    expect(step.sentences.length).toBeGreaterThanOrEqual(2);
    for (const s of step.sentences) expect(s.length).toBeLessThanOrEqual(48);
    const tail = flushSpeechTail("最后一句没有句号\n```js\nlet x=1;");
    expect(tail).toEqual(["最后一句没有句号"]);
  });
});

describe("voiceDictation speaking phase", () => {
  it("keeps default turn-finished behaviour when hasSpeech is false/absent", () => {
    const base = { ...initialVoiceLoopState(), phase: "responding" as const };
    const done = transitionVoiceLoop(base, { type: "turn-finished" });
    expect(done.state.phase).toBe("listening");
    expect(done.effects[0]?.type).toBe("restart-dictation");
  });

  it("enters speaking with mic stopped, then resumes listening after speech finishes", () => {
    const base = { ...initialVoiceLoopState(), phase: "responding" as const };
    const speaking = transitionVoiceLoop(base, { type: "turn-finished", hasSpeech: true });
    expect(speaking.state.phase).toBe("speaking");
    expect(speaking.effects).toEqual([{ type: "stop-dictation" }]);

    const resumed = transitionVoiceLoop(speaking.state, { type: "speech-finished" });
    expect(resumed.state.phase).toBe("listening");
    expect(resumed.state.roundId).toBe(speaking.state.roundId + 1);
    expect(resumed.effects).toEqual([
      {
        type: "restart-dictation",
        clearInput: true,
        delayMs: VOICE_CONTINUOUS_RESTART_DELAY_MS + 300,
      },
    ]);
    // A late duplicate speech-finished after returning to listening is ignored.
    expect(transitionVoiceLoop(resumed.state, { type: "speech-finished" }).state).toBe(resumed.state);
    expect(VOICE_CONTINUOUS_RESTART_DELAY_MS).toBeGreaterThan(0);
  });

  it("interrupts speech via wave-click and respects non-continuous mode", () => {
    const base = {
      ...initialVoiceLoopState(),
      phase: "responding" as const,
      continuous: false,
    };
    const speaking = transitionVoiceLoop(base, { type: "turn-finished", hasSpeech: true });
    const interrupted = transitionVoiceLoop(speaking.state, { type: "wave-click", text: "" });
    expect(interrupted.state.phase).toBe("listening");

    const nonContDone = transitionVoiceLoop(speaking.state, { type: "speech-finished" });
    expect(nonContDone.state.phase).toBe("paused");
  });
});
