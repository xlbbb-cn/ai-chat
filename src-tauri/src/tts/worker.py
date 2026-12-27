"""MOSS-TTS-Nano ONNX CPU worker speaking length-prefixed binary frames.

Protocol (shared with `crate::speech_ipc`):
  frame = <u32 LE json_len><utf-8 JSON header><"bytes" raw bytes>

Commands on stdin:
  load  {modelDir, cpuThreads}      -> loaded {voices}
  speak {id, text, voice}           -> audio {id, sampleRate, channels} + WAV bytes
  cancel                             -> cancels the in-flight `speak` (cancelled)
  shutdown                           -> exits cleanly

Only numpy + onnxruntime (inside OrtCpuRuntime) + sentencepiece are imported;
no torch, torchaudio or WeTextProcessing.
"""
import io
import json
import os
import queue
import struct
import sys
import threading
import traceback
import wave

_py_stdout = sys.stdout
sys.stdout = sys.stderr
sys.stderr.reconfigure(encoding="utf-8", errors="replace")
_OUT = _py_stdout.buffer
_IN = sys.stdin.buffer


def send(obj, payload=b""):
    hdr = dict(obj)
    hdr["bytes"] = len(payload)
    raw = json.dumps(hdr, ensure_ascii=True).encode("utf-8")
    _OUT.write(struct.pack("<I", len(raw)) + raw + payload)
    _OUT.flush()


def read_exact(n):
    buf = bytearray()
    while len(buf) < n:
        chunk = _IN.read(n - len(buf))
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
        raise ValueError("bad frame header length")
    hraw = read_exact(hlen)
    if hraw is None:
        return None, None
    hdr = json.loads(hraw.decode("utf-8"))
    nbytes = int(hdr.get("bytes", 0))
    if nbytes < 0 or nbytes > 512 * 1024 * 1024:
        raise ValueError("bad frame payload length")
    payload = read_exact(nbytes) if nbytes else b""
    if payload is None:
        return None, None
    return hdr, payload


class SynthesisCancelled(Exception):
    pass


def main():
    try:
        import numpy as np
        import sentencepiece as spm
        from ort_cpu_runtime import OrtCpuRuntime
        from tts_robust_normalizer_single_script import normalize_tts_text
    except Exception as exc:
        send({"type": "fatal", "message": "导入 TTS Python 依赖失败: " + str(exc)})
        sys.exit(1)

    send({"type": "hello"})

    inbox = queue.Queue()
    cancel_event = threading.Event()

    def stdin_reader():
        while True:
            try:
                hdr, payload = read_frame()
            except Exception:
                inbox.put(None)
                return
            if hdr is None:
                inbox.put(None)
                return
            if hdr.get("cmd") == "cancel":
                cancel_event.set()
            inbox.put((hdr, payload))

    threading.Thread(target=stdin_reader, daemon=True).start()

    rt = None
    sp = None
    codes_map = {}
    voices = []
    load_key = None
    default_voice = "Junhao"

    while True:
        item = inbox.get()
        if item is None:
            break
        hdr, _payload = item
        cmd = hdr.get("cmd")
        try:
            if cmd == "shutdown":
                break
            if cmd == "load":
                model_dir = str(hdr.get("modelDir", ""))
                threads = max(1, min(16, int(hdr.get("cpuThreads", 4))))
                key = (model_dir, threads)
                if rt is None or load_key != key:
                    rt = OrtCpuRuntime(model_dir=model_dir, thread_count=threads)
                    sp = spm.SentencePieceProcessor()
                    sp.load(model_dir.rstrip("/\\") + "/MOSS-TTS-Nano-100M-ONNX/tokenizer.model")
                    codes_map = {
                        v["voice"]: v["prompt_audio_codes"]
                        for v in rt.manifest["builtin_voices"]
                    }
                    voices = [
                        {"id": v["voice"], "group": v.get("group", "")}
                        for v in rt.manifest["builtin_voices"]
                    ]
                    if voices:
                        default_voice = voices[0]["id"]
                    load_key = key
                send({"type": "loaded", "voices": voices, "defaultVoice": default_voice})
            elif cmd == "speak":
                req_id = hdr.get("id")
                # Drop any cancellation belonging to an earlier request, not this one.
                cancel_event.clear()
                if rt is None:
                    send({"type": "error", "id": req_id, "message": "TTS 模型尚未加载"})
                    continue
                text = normalize_tts_text(str(hdr.get("text", "")))
                if not text.strip():
                    send({"type": "error", "id": req_id, "message": "朗读文本为空"})
                    continue
                voice = str(hdr.get("voice", ""))
                if voice not in codes_map:
                    voice = default_voice if default_voice in codes_map else next(iter(codes_map))

                def on_frame(*_args):
                    if cancel_event.is_set():
                        raise SynthesisCancelled()

                try:
                    token_ids = sp.encode(text, out_type=int)
                    rows = rt.build_voice_clone_request_rows(codes_map[voice], token_ids)
                    frames = rt.generate_audio_frames(rows, on_frame=on_frame)
                    if cancel_event.is_set():
                        raise SynthesisCancelled()
                    ch, _n = rt.decode_full_audio(frames)
                    arr = np.stack(ch, axis=-1) if len(ch) > 1 else np.asarray(ch[0])
                    pcm16 = (np.clip(arr, -1.0, 1.0) * 32767.0).round().astype("<i2")
                    channels = int(pcm16.shape[1]) if pcm16.ndim == 2 else 1
                    buf = io.BytesIO()
                    with wave.open(buf, "wb") as wf:
                        wf.setnchannels(channels)
                        wf.setsampwidth(2)
                        wf.setframerate(48000)
                        wf.writeframes(pcm16.tobytes())
                    send(
                        {
                            "type": "audio",
                            "id": req_id,
                            "sampleRate": 48000,
                            "channels": channels,
                            "samples": int(arr.shape[0]),
                        },
                        buf.getvalue(),
                    )
                except SynthesisCancelled:
                    send({"type": "cancelled", "id": req_id})
                except Exception as exc:
                    traceback.print_exc(file=sys.stderr)
                    send({"type": "error", "id": req_id, "message": str(exc)})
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
