# Local SenseVoice ASR worker (Python sherpa-onnx 2.0.4, pure ONNX — no torch).
#
# Protocol (stdin/stdout binary frames, see Rust speech_ipc.rs):
#   <u32 LE header_len> <UTF-8 JSON header> <header["bytes"] payload bytes>
# Commands (Rust -> Python):
#   {"cmd": "start", "modelDir", "language", "useItn", "numThreads"} -> loads
#       recognizer once per option set, fresh VAD -> {"type": "ready"}
#   {"cmd": "reset"} -> fresh VAD + transcript buffer -> {"type": "reset-ok"}
#   {"cmd": "window", "silence": bool} + 512 f32le (16 kHz mono) -> VAD + decode
#   {"cmd": "shutdown"} -> exit loop cleanly
# Events (Python -> Rust):
#   {"type": "hello"} / {"type": "ready"} / {"type": "reset-ok"}
#   {"type": "partial", "text": ...}   (interim decode of current utterance)
#   {"type": "segment", "text": ...}   (completed VAD segment, even if empty)
#   {"type": "error", "message": ...}

import json
import os
import queue
import struct
import sys
import threading
import time
import traceback

# Redirect Python prints to stderr; protocol frames use the saved binary stdout.
_py_stdout = sys.stdout
sys.stdout = sys.stderr
sys.stderr.reconfigure(encoding="utf-8", errors="replace")
_out = _py_stdout.buffer
_in = sys.stdin.buffer

SAMPLE_RATE = 16000
WINDOW_SIZE = 512
VAD_THRESHOLD = 0.6
VAD_MIN_SILENCE_SECS = 0.1
VAD_MIN_SPEECH_SECS = 0.25
VAD_MAX_SPEECH_SECS = 8.0
BASE_INTERIM_INTERVAL = 0.2


def send(obj, payload=b""):
    hdr = dict(obj)
    hdr["bytes"] = len(payload)
    raw = json.dumps(hdr, ensure_ascii=True).encode("utf-8")
    _out.write(struct.pack("<I", len(raw)) + raw + payload)
    _out.flush()


def read_exact(n):
    buf = bytearray()
    while len(buf) < n:
        chunk = _in.read(n - len(buf))
        if not chunk:
            return None
        buf.extend(chunk)
    return bytes(buf)


def read_frame():
    head = read_exact(4)
    if head is None:
        return None, None
    (hlen,) = struct.unpack("<I", head)
    if hlen <= 0 or hlen > 4 * 1024 * 1024:
        raise ValueError("invalid frame header length %d" % hlen)
    hraw = read_exact(hlen)
    if hraw is None:
        return None, None
    hdr = json.loads(hraw.decode("utf-8"))
    nbytes = int(hdr.get("bytes", 0))
    payload = read_exact(nbytes) if nbytes else b""
    if payload is None:
        return None, None
    return hdr, payload


def transcribe(recognizer, samples):
    if samples is None or len(samples) == 0:
        return ""
    st = recognizer.create_stream()
    st.accept_waveform(SAMPLE_RATE, samples)
    recognizer.decode_stream(st)
    text = (st.result.text or "").strip()
    if sum(1 for c in text if c.isalnum()) == 0:
        return ""
    return text


def main():
    import numpy as np
    import sherpa_onnx as so

    send({"type": "hello"})

    inbox = queue.Queue()
    gen_counter = [0]

    def stdin_reader():
        while True:
            try:
                hdr, payload = read_frame()
            except Exception:
                hdr, payload = None, b""
            if hdr is None:
                inbox.put((None, None, b"", gen_counter[0]))
                return
            cmd = hdr.get("cmd")
            if cmd == "reset":
                gen_counter[0] += 1
            inbox.put((cmd, hdr, payload, gen_counter[0]))

    threading.Thread(target=stdin_reader, daemon=True).start()

    recognizer = None
    rec_key = None
    vad = None
    buf = np.zeros(0, dtype=np.float32)
    speech_started = False
    last_decode = time.monotonic()
    interim_interval = BASE_INTERIM_INTERVAL
    last_partial = ""
    current_model_dir = ""
    state_gen = -1
    pending_item = None

    def build_vad():
        cfg = so.VadModelConfig()
        cfg.silero_vad.model = current_model_dir.rstrip("/\\") + "/silero_vad.onnx"
        cfg.silero_vad.threshold = VAD_THRESHOLD
        cfg.silero_vad.min_silence_duration = VAD_MIN_SILENCE_SECS
        cfg.silero_vad.min_speech_duration = VAD_MIN_SPEECH_SECS
        cfg.silero_vad.max_speech_duration = VAD_MAX_SPEECH_SECS
        cfg.silero_vad.window_size = WINDOW_SIZE
        cfg.sample_rate = SAMPLE_RATE
        cfg.num_threads = 1
        return so.VoiceActivityDetector(cfg, 20.0)

    def reset_session():
        nonlocal vad, buf, speech_started, last_decode, interim_interval, last_partial
        vad = build_vad()
        buf = np.zeros(0, dtype=np.float32)
        speech_started = False
        last_decode = time.monotonic()
        interim_interval = BASE_INTERIM_INTERVAL
        last_partial = ""

    while True:
        if pending_item is not None:
            item = pending_item
            pending_item = None
        else:
            item = inbox.get()
        cmd, hdr, payload, item_gen = item
        if cmd is None or cmd == "shutdown":
            break
        try:
            if cmd == "start":
                model_dir = str(hdr.get("modelDir", ""))
                language = str(hdr.get("language", "auto"))
                use_itn = bool(hdr.get("useItn", True))
                num_threads = int(hdr.get("numThreads", 2))
                current_model_dir = model_dir
                key = (model_dir, language, use_itn, num_threads)
                if recognizer is None or rec_key != key:
                    recognizer = so.OfflineRecognizer.from_sense_voice(
                        model=model_dir.rstrip("/\\") + "/model.int8.onnx",
                        tokens=model_dir.rstrip("/\\") + "/tokens.txt",
                        num_threads=num_threads,
                        use_itn=use_itn,
                        language=language,
                    )
                    rec_key = key
                state_gen = item_gen
                reset_session()
                send({"type": "ready"})
                continue

            if cmd == "reset":
                state_gen = item_gen
                reset_session()
                send({"type": "reset-ok"})
                continue

            if cmd != "window" or vad is None or recognizer is None:
                continue
            if item_gen != state_gen or len(payload) != WINDOW_SIZE * 4:
                continue

            # Coalesce already-arrived windows of the current generation so
            # backlog draining is one queue read per burst.
            batch = [(payload, bool(hdr.get("silence")))]
            while True:
                try:
                    nxt = inbox.get_nowait()
                except queue.Empty:
                    break
                ncmd, nhdr, npayload, ngen = nxt
                if ncmd == "window" and ngen == item_gen and len(npayload) == WINDOW_SIZE * 4:
                    batch.append((npayload, bool(nhdr.get("silence"))))
                    continue
                pending_item = nxt
                break

            silence_arr = np.zeros(WINDOW_SIZE, dtype=np.float32)
            for bpayload, bsilence in batch:
                raw = np.frombuffer(bpayload, dtype="<f4").astype(np.float32, copy=True)
                vad.accept_waveform(silence_arr if bsilence else raw)
                buf = np.concatenate((buf, raw)) if len(buf) else raw
                if not speech_started and vad.is_speech_detected():
                    speech_started = True
                    last_decode = time.monotonic()
                if not speech_started and len(buf) > 10 * WINDOW_SIZE:
                    buf = buf[len(buf) - 10 * WINDOW_SIZE :]

                # Completed VAD segments first — copy samples BEFORE vad.pop()
                # because vad.front references VAD's internal queue.
                while not vad.empty():
                    seg = vad.front
                    seg_samples = np.asarray(seg.samples, dtype=np.float32).copy()
                    vad.pop()
                    text = transcribe(recognizer, seg_samples)
                    send({"type": "segment", "text": text})
                    buf = np.zeros(0, dtype=np.float32)
                    speech_started = False
                    last_partial = ""

                now = time.monotonic()
                if speech_started and now - last_decode >= interim_interval:
                    last_decode = now
                    t0 = time.monotonic()
                    text = transcribe(recognizer, buf)
                    took = time.monotonic() - t0
                    interim_interval = max(BASE_INTERIM_INTERVAL, took * 1.5)
                    if text and text != last_partial:
                        last_partial = text
                        send({"type": "partial", "text": text})
        except Exception as exc:
            traceback.print_exc(file=sys.stderr)
            send({"type": "error", "message": str(exc)})


if __name__ == "__main__":
    try:
        main()
    except SystemExit:
        raise
    except Exception:
        traceback.print_exc()
        os._exit(1)
    else:
        sys.stderr.flush()
        os._exit(0)
