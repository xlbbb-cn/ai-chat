/**
 * Sentence-level TTS queue over Web Audio (`AudioContext`).
 *
 * A single sequential loop synthesizes sentences in exact push order (the
 * backend runs one warm Python worker anyway) while Web Audio schedules the
 * resulting buffers back-to-back. That gives natural sentence pipelining —
 * sentence N+1 synthesizes while sentence N is playing — with zero risk of
 * out-of-order audio. `stop()` silences immediately and drops all queued work.
 */

export interface TtsSpeechQueueOptions {
  synthesize: (text: string) => Promise<ArrayBuffer>;
  onIdle?: () => void;
  onError?: (message: string) => void;
}

interface ScheduledVoice {
  source: AudioBufferSourceNode;
  gain: GainNode;
}

function toArrayBuffer(value: unknown): ArrayBuffer {
  if (value instanceof ArrayBuffer) return value;
  if (ArrayBuffer.isView(value)) {
    const view = value as ArrayBufferView;
    return view.buffer.slice(view.byteOffset, view.byteOffset + view.byteLength) as ArrayBuffer;
  }
  throw new Error("无效的音频返回格式");
}

let sharedPreviewCtx: AudioContext | null = null;

/** Play a single WAV buffer once (Settings "试听" preview). */
export async function playWavOnce(bytes: ArrayBuffer): Promise<void> {
  if (!sharedPreviewCtx || sharedPreviewCtx.state === "closed") {
    sharedPreviewCtx = new AudioContext();
  }
  if (sharedPreviewCtx.state === "suspended") {
    // Never block playback on resume() resolving (no-user-gesture policy).
    void sharedPreviewCtx.resume().catch(() => {});
  }
  const audio = await sharedPreviewCtx.decodeAudioData(toArrayBuffer(bytes).slice(0));
  await new Promise<void>((resolve) => {
    const source = sharedPreviewCtx!.createBufferSource();
    source.buffer = audio;
    source.connect(sharedPreviewCtx!.destination);
    source.onended = () => {
      source.disconnect();
      resolve();
    };
    source.start();
  });
}

export class TtsSpeechQueue {
  private readonly synthesize: (text: string) => Promise<ArrayBuffer>;
  private readonly onIdle?: () => void;
  private readonly onError?: (message: string) => void;

  private ctx: AudioContext | null = null;
  private texts: string[] = [];
  private activeSources: ScheduledVoice[] = [];
  private nextStartTime = 0;
  private busy = false;
  private loopRunning = false;
  private epoch = 1;
  private idleFired = true;
  private disposed = false;

  constructor(options: TtsSpeechQueueOptions) {
    this.synthesize = options.synthesize;
    this.onIdle = options.onIdle;
    this.onError = options.onError;
  }

  hasPending(): boolean {
    return this.busy || this.texts.length > 0 || this.activeSources.length > 0;
  }

  push(text: string): void {
    if (this.disposed) return;
    const trimmed = text.trim();
    if (!trimmed) return;
    this.texts.push(trimmed);
    this.idleFired = false;
    if (!this.loopRunning) {
      this.loopRunning = true;
      void this.pumpLoop(this.epoch);
    }
  }

  private async pumpLoop(epoch: number): Promise<void> {
    while (epoch === this.epoch && !this.disposed) {
      const text = this.texts.shift();
      if (text === undefined) break;
      this.busy = true;
      try {
        const raw = await this.synthesize(text);
        if (epoch !== this.epoch || this.disposed) break;
        const ctx = this.ensureContext();
        const audio = await ctx.decodeAudioData(toArrayBuffer(raw).slice(0));
        if (epoch !== this.epoch || this.disposed) break;
        // Schedule immediately even if suspended: Web Audio plays queued
        // sources once resume() takes effect. Awaiting resume() can hang the
        // whole sentence queue forever when user activation is absent.
        if (ctx.state === "suspended") void ctx.resume().catch(() => {});

        const source = ctx.createBufferSource();
        const gain = ctx.createGain();
        gain.gain.value = 1;
        source.buffer = audio;
        source.connect(gain);
        gain.connect(ctx.destination);

        const when = Math.max(ctx.currentTime + 0.03, this.nextStartTime);
        this.nextStartTime = when + audio.duration;

        const entry: ScheduledVoice = { source, gain };
        this.activeSources.push(entry);
        source.onended = () => {
          this.activeSources = this.activeSources.filter((item) => item !== entry);
          try {
            source.disconnect();
            gain.disconnect();
          } catch {
            /* already disconnected */
          }
          this.checkIdle(epoch);
        };
        source.start(when);
      } catch (err) {
        if (epoch === this.epoch && !this.disposed) {
          const message = String(err ?? "").replace(/^Error:\s*/, "");
          if (message && message !== "cancelled") this.onError?.(message);
        }
      } finally {
        if (epoch === this.epoch && !this.disposed) {
          this.busy = false;
          this.checkIdle(epoch);
        }
      }
    }
    if (epoch === this.epoch) {
      this.loopRunning = false;
      this.busy = false;
      this.checkIdle(epoch);
    }
  }

  private checkIdle(epoch: number): void {
    if (epoch !== this.epoch || this.disposed || this.idleFired) return;
    if (!this.busy && this.texts.length === 0 && this.activeSources.length === 0) {
      this.idleFired = true;
      queueMicrotask(() => {
        if (epoch === this.epoch && !this.disposed) this.onIdle?.();
      });
    }
  }

  private ensureContext(): AudioContext {
    if (!this.ctx || this.ctx.state === "closed") {
      this.ctx = new AudioContext();
    }
    return this.ctx;
  }

  /** Immediate silence; never fires `onIdle` afterwards. */
  stop(): void {
    this.epoch += 1;
    this.loopRunning = false;
    this.busy = false;
    this.texts = [];
    this.idleFired = true;
    this.nextStartTime = 0;
    const playing = this.activeSources;
    this.activeSources = [];
    for (const { source, gain } of playing) {
      source.onended = null;
      try {
        source.stop();
      } catch {
        /* not started or already stopped */
      }
      try {
        source.disconnect();
        gain.disconnect();
      } catch {
        /* ignore */
      }
    }
  }

  dispose(): void {
    this.stop();
    this.disposed = true;
    if (this.ctx && this.ctx.state !== "closed") {
      void this.ctx.close().catch(() => {});
    }
    this.ctx = null;
  }
}
