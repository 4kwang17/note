"""Voice server of the Notes app (Blue Archive characters, Arona, Megumin, and Whisper for dictation).

    .venv/Scripts/python server.py        # http://127.0.0.1:8765/
    .venv/Scripts/python server.py --pipe # no port: requests on stdin, replies on stdout (how Notes runs it)

Notes reads pages aloud and takes dictation with it, running it with --pipe as its own child process, so no port is
opened. Run alone, it answers over HTTP (also under /voice/*).

English (the default): Kokoro speaks the text with native pronunciation and Seed-VC v2 converts it to the character's
voice, copied from a reference clip that the character's own (Japanese-only) model records once into voice/refs/.
Japanese (ja), Korean (ko) and Chinese (zh) use Qwen3-TTS with the same
reference clip. English and Qwen share the GPU by taking turns: a request waits for the other engine's current sentence,
then stops that process and waits for it to exit before loading its own. Each stays loaded across consecutive requests.
VITS supplies reference clips and the English fallback when Seed-VC is missing. Whisper runs independently. Accent applies only to English.

    GET /voices                                       -> [{"id": "arona", "label": "Arona", "group": "Blue Archive"}, ...]
    GET /tts?voice=arona&text=...&speed=1[&lang=en|ko|ja|zh][&accent=0.3]   -> audio/wav  (accent: 0 American .. 1 Japanese)
    POST /stt[?lang=en]  body: a WAV recording         -> {"text": "..."}  (dictation: Whisper in stt.py, loaded on first use)
    GET /stt                                          -> {"ready": true} once Whisper is loaded (call it as recording starts)

With --pipe, one JSON request per line on stdin and one reply per line on stdout, carrying the request's "id" (replies
can come out of order); it exits when stdin closes:

    {"id": 1, "op": "voices"}                                          -> {"id": 1, "voices": [...], "ready": false}
                                                (ready: the initial English warm-up has finished; stays true across swaps)
    {"id": 2, "op": "tts", "voice": "arona", "text": "...", "speed": 1[, "lang": "en"|"ko"|"ja"|"zh"][, "accent": 0.3]}
                                                                       -> {"id": 2, "audio": <base64 WAV>}
    {"id": 3, "op": "stt", "audio": <base64 WAV>[, "lang": "en"]}      -> {"id": 3, "text": "..."}
    {"id": 4, "op": "stt"}                                             -> {"id": 4, "ready": true} once Whisper is loaded
    anything that fails                                                -> {"id": ..., "error": "..."}
"""
from __future__ import annotations

import argparse
import base64
import io
import json
import os
import subprocess
import sys
import threading
import wave
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

import numpy as np

HERE = Path(__file__).resolve().parent
MODELS = HERE / "models"
REFS = HERE / "refs"  # reference clips, one per voice (delete one to re-record it)

# what each character says in its reference clip: ~8 s of natural, friendly speech
REFERENCE_LINE = "先生、おはようございます。今日もいい天気ですね。一緒にお勉強、頑張りましょう！わからないところがあったら、いつでも聞いてくださいね。"


def ba_speakers() -> list[str]:
    try:
        return json.loads((MODELS / "bluearchive" / "saved_model" / "config.json").read_text("utf-8"))["speakers"]
    except (OSError, ValueError, KeyError):
        return []


# voice id -> (character model, speaker id, label, group)
VOICES: dict[str, tuple[str, int, str, str]] = {}
if (MODELS / "arona").exists():
    VOICES["arona"] = ("arona", 0, "Arona", "Blue Archive")
if (MODELS / "megumin").exists():
    VOICES["megumin"] = ("megumin", 0, "Megumin", "KonoSuba")
for i, name in enumerate(ba_speakers()):
    if name.startswith("JP_") and name not in {"JP_Main", "JP_NP0013"}:
        VOICES[f"ba-{name[3:].lower()}"] = ("bluearchive", i, name[3:] + (" (BA model)" if name == "JP_Arona" else ""), "Blue Archive")
ENGLISH = (MODELS / "seed-vc").exists()
# Set once the warm-up has loaded the English voices (or failed: reading then shows why).
READY = threading.Event()


class Engine:
    """A model process, started on first use; one request at a time."""

    def __init__(self, script: str, *args: str):
        self.cmd = [sys.executable, str(HERE / script), *args]
        self.proc: subprocess.Popen[str] | None = None
        self.lock = threading.Lock()

    def request(self, req: dict) -> tuple[int, np.ndarray]:
        reply = self.call(req)
        return reply["rate"], np.frombuffer(base64.b64decode(reply["audio"]), dtype=np.float32)

    def stop(self) -> None:
        with self.lock:
            if self.proc is not None:
                with self.proc as proc:  # closes the pipes and waits, including after kill
                    if proc.poll() is None:
                        proc.terminate()
                        try:
                            proc.wait(timeout=5)
                        except subprocess.TimeoutExpired:
                            proc.kill()
                self.proc = None

    def call(self, req: dict) -> dict:
        line = ""
        with self.lock:
            for _ in range(2):  # a crashed engine is restarted once
                if self.proc is None or self.proc.poll() is not None:
                    self.proc = subprocess.Popen(self.cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")
                assert self.proc.stdin and self.proc.stdout
                try:
                    self.proc.stdin.write(json.dumps(req) + "\n")
                    self.proc.stdin.flush()
                    line = self.proc.stdout.readline()
                except OSError:
                    line = ""
                if line:
                    break
                self.proc.kill()
                self.proc.wait()
        if not line:
            raise RuntimeError(f"{Path(self.cmd[1]).stem} engine exited (see the server console)")
        reply = json.loads(line)
        if "error" in reply:
            raise RuntimeError(reply["error"])
        return reply


ENGINES = {k: Engine("engine.py", k) for k in {v[0] for v in VOICES.values()}}
ENGLISH_ENGINE = Engine("english.py")
QWEN_ENGINE = Engine("qwen.py")
STT_ENGINE = Engine("stt.py")
_ref_lock = threading.Lock()
_swap_lock = threading.Lock()


def reference_clip(voice: str) -> Path:
    """The character speaking REFERENCE_LINE with its own model (recorded on first use)."""
    path = REFS / f"{voice}.wav"
    with _ref_lock:
        if not path.exists():
            kind, speaker, *_ = VOICES[voice]
            rate, samples = ENGINES[kind].request({"text": REFERENCE_LINE, "speaker": speaker, "speed": 1.0, "lang": "ja"})
            REFS.mkdir(exist_ok=True)
            path.write_bytes(wav_bytes(rate, samples))
    return path


def synth(voice: str, text: str, speed: float, lang: str = "en", accent: float | None = None) -> tuple[int, np.ndarray]:
    kind, speaker, *_ = VOICES[voice]
    qwen = lang in ("ja", "ko", "zh")
    if not ENGLISH and not qwen:
        return ENGINES[kind].request({"text": text, "speaker": speaker, "speed": speed, "lang": lang})
    req = {"text": text, "ref": str(reference_clip(voice)), "speed": speed}
    with _swap_lock:
        if qwen:
            ENGLISH_ENGINE.stop()
            return QWEN_ENGINE.request({**req, "ref_text": REFERENCE_LINE, "lang": lang})
        QWEN_ENGINE.stop()
        if accent is not None:  # 0 = American .. 1 = Japanese; english.py has the default
            req["accent"] = max(0.0, min(1.0, accent))
        return ENGLISH_ENGINE.request(req)


def warm_up() -> None:
    """Load Kokoro + Seed-VC, then record any missing reference clips (first run only; ~0.1 s each once a model is loaded)."""
    try:
        synth("arona" if "arona" in VOICES else next(iter(VOICES)), "Ready.", 1.0)
        print("English voices ready.", flush=True)
        missing = [v for v in VOICES if not (REFS / f"{v}.wav").exists()]
        for v in missing:
            reference_clip(v)
        if missing:
            print(f"Recorded {len(missing)} reference clips into {REFS}.", flush=True)
    except Exception as e:
        print(f"warm-up failed: {e}", file=sys.stderr, flush=True)
    finally:
        READY.set()


def read_wav(data: bytes) -> tuple[int, np.ndarray]:
    """A PCM WAV as float32 mono samples."""
    with wave.open(io.BytesIO(data), "rb") as w:
        rate, channels, width = w.getframerate(), w.getnchannels(), w.getsampwidth()
        frames = w.readframes(w.getnframes())
    if width != 2:
        raise ValueError("need 16-bit PCM")
    samples = np.frombuffer(frames, dtype="<i2").astype(np.float32) / 32768.0
    if channels > 1:
        samples = samples.reshape(-1, channels).mean(axis=1)
    return rate, samples


def wav_bytes(rate: int, samples: np.ndarray) -> bytes:
    pcm = (np.clip(samples, -1, 1) * 32767).astype("<i2").tobytes()
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(pcm)
    return buf.getvalue()


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "NotesVoice"

    def send(self, status: int, body: bytes, ctype: str) -> None:
        self.send_response(status)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Access-Control-Allow-Origin", "*")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self) -> None:
        url = urlsplit(self.path)
        path = url.path[len("/voice"):] if url.path.startswith("/voice/") else url.path  # via the site's /voice/* proxy, or direct
        if path == "/voices":
            body = voice_list()
            return self.send(200, json.dumps(body).encode(), "application/json")
        if path == "/stt":
            try:
                STT_ENGINE.call({"audio": "", "rate": 16000})
            except Exception as e:
                return self.send(500, str(e).encode(), "text/plain; charset=utf-8")
            return self.send(200, b'{"ready": true}', "application/json")
        if path == "/tts":
            q = {k: v[0] for k, v in parse_qs(url.query).items()}
            voice = q.get("voice", "")
            text = q.get("text", "").strip()[:1000]
            if voice not in VOICES or not text:
                return self.send(400, b"need ?voice=<id>&text=...", "text/plain")
            try:
                accent = float(q["accent"]) if "accent" in q else None
                rate, samples = synth(voice, text, max(0.5, min(2.0, float(q.get("speed", 1)))), q.get("lang", "en"), accent)
            except Exception as e:
                return self.send(500, str(e).encode(), "text/plain; charset=utf-8")
            return self.send(200, wav_bytes(rate, samples), "audio/wav")
        self.send(HTTPStatus.NOT_FOUND, b"Not found", "text/plain")

    def do_POST(self) -> None:
        url = urlsplit(self.path)
        path = url.path[len("/voice"):] if url.path.startswith("/voice/") else url.path
        if path != "/stt":
            return self.send(HTTPStatus.NOT_FOUND, b"Not found", "text/plain")
        length = int(self.headers.get("Content-Length") or 0)
        if not 0 < length <= 50 * 1024 * 1024:  # about 8 minutes of 48 kHz audio
            return self.send(400, b"send a WAV recording (up to 50 MB)", "text/plain")
        body = self.rfile.read(length)
        lang = parse_qs(url.query).get("lang", [""])[0].strip() or None
        try:
            rate, samples = read_wav(body)
            reply = STT_ENGINE.call({"audio": base64.b64encode(samples.astype(np.float32).tobytes()).decode(), "rate": rate, "lang": lang})
        except Exception as e:
            return self.send(500, str(e).encode(), "text/plain; charset=utf-8")
        return self.send(200, json.dumps({"text": reply.get("text", "")}).encode(), "application/json")

    def log_message(self, fmt: str, *args) -> None:
        sys.stderr.write(f"{self.address_string()} {fmt % args}\n")


def voice_list() -> list[dict]:
    return [{"id": k, "label": v[2], "group": v[3]} for k, v in VOICES.items()]


def pipe() -> None:
    """--pipe: requests on stdin, replies on stdout (see the top); each request runs on its own thread."""
    out = sys.stdout
    sys.stdout = sys.stderr  # prints (the warm-up's) go to the log; stdout is for replies
    lock = threading.Lock()
    if ENGLISH:  # load Kokoro + Seed-VC now (~45 s) rather than on the first reading
        threading.Thread(target=warm_up, daemon=True).start()
    else:
        READY.set()

    def handle(req: dict) -> None:
        try:
            op = req.get("op")
            if op == "voices":
                reply = {"voices": voice_list(), "ready": READY.is_set()}
            elif op == "tts":
                voice, text = str(req.get("voice", "")), str(req.get("text", "")).strip()[:1000]
                if voice not in VOICES or not text:
                    raise ValueError("need a voice and text")
                accent = float(req["accent"]) if req.get("accent") is not None else None
                rate, samples = synth(voice, text, max(0.5, min(2.0, float(req.get("speed", 1)))), req.get("lang") or "en", accent)
                reply = {"audio": base64.b64encode(wav_bytes(rate, samples)).decode()}
            elif op == "stt" and not req.get("audio"):
                STT_ENGINE.call({"audio": "", "rate": 16000})
                reply = {"ready": True}
            elif op == "stt":
                rate, samples = read_wav(base64.b64decode(req["audio"]))
                heard = STT_ENGINE.call({"audio": base64.b64encode(samples.astype(np.float32).tobytes()).decode(), "rate": rate, "lang": req.get("lang") or None})
                reply = {"text": heard.get("text", "")}
            else:
                reply = {"error": f"unknown op {op!r}"}
        except Exception as e:
            reply = {"error": str(e) or type(e).__name__}
        reply["id"] = req.get("id")
        with lock:
            out.write(json.dumps(reply) + "\n")
            out.flush()

    for line in sys.stdin:
        try:
            req = json.loads(line)
        except ValueError:
            continue
        threading.Thread(target=handle, args=(req,), daemon=True).start()
    os._exit(0)  # stdin closed: Notes quit (the model processes exit in turn when their stdin pipes close)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--port", type=int, default=8765)
    ap.add_argument("--host", default="127.0.0.1")
    ap.add_argument("--exit-with-parent", action="store_true", help="exit when stdin closes (used when a site's serve.py starts this)")
    ap.add_argument("--pipe", action="store_true", help="no port: requests on stdin, replies on stdout (how Notes runs this)")
    a = ap.parse_args()
    if not VOICES:
        sys.exit("No models found: run download.py first.")
    if a.pipe:
        mode = "English via Kokoro + Seed-VC v2" if ENGLISH else "English via VITS (Seed-VC not downloaded)"
        print(f"Voices over stdin/stdout ({len(VOICES)} voices, {mode})", file=sys.stderr, flush=True)
        return pipe()
    if a.exit_with_parent:  # the model processes exit in turn when their stdin pipes close
        threading.Thread(target=lambda: (sys.stdin.read(), os._exit(0)), daemon=True).start()
    mode = "English via Kokoro + Seed-VC v2" if ENGLISH else "English via VITS (Seed-VC not downloaded)"
    print(f"Study Hub voices on http://{a.host}:{a.port}/ ({len(VOICES)} voices, {mode})", flush=True)
    if ENGLISH:  # load Kokoro + Seed-VC now (~30 s) rather than on the first "Listen"
        threading.Thread(target=warm_up, daemon=True).start()
    ThreadingHTTPServer((a.host, a.port), Handler).serve_forever()


if __name__ == "__main__":
    main()
