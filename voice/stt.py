"""Speech to text for dictation (Notes' microphone button): Whisper via transformers.

Run by server.py as a model process like engine.py: one JSON request per line on stdin, one reply per line on stdout.

    {"audio": <base64 float32 mono samples>, "rate": 48000, "lang": "en" | "ko" | ... | null}
    -> {"text": "..."}  or  {"error": "..."}

The model is openai/whisper-small by default (multilingual; set STUDY_STT_MODEL to change it, e.g. openai/whisper-base.en
for faster English only). It runs on the GPU when CUDA is available. Audio longer than 30 s is read in 30 s chunks.
"""
from __future__ import annotations

import base64
import json
import os
import sys

import numpy as np

import voice_device  # before torch

MODEL = os.environ.get("STUDY_STT_MODEL", "openai/whisper-small")


def load():
    import torch
    from transformers import pipeline

    device = voice_device.pick()
    return pipeline(
        "automatic-speech-recognition",
        model=MODEL,
        device=0 if device == "cuda" else device,
        torch_dtype=voice_device.half(device),
        chunk_length_s=30,
    )


def to_16k(samples: np.ndarray, rate: int) -> np.ndarray:
    """Whisper hears 16 kHz; other rates are resampled (linear is plenty for speech)."""
    if rate == 16000 or len(samples) == 0:
        return samples
    n = int(round(len(samples) * 16000 / rate))
    return np.interp(np.linspace(0, len(samples) - 1, n), np.arange(len(samples)), samples).astype(np.float32)


def main() -> None:
    asr = load()
    for line in sys.stdin:
        try:
            req = json.loads(line)
            samples = np.frombuffer(base64.b64decode(req["audio"]), dtype=np.float32)
            audio = to_16k(samples, int(req.get("rate", 16000)))
            kwargs = {"task": "transcribe"}
            if req.get("lang") and not MODEL.endswith(".en"):
                kwargs["language"] = req["lang"]
            text = asr({"raw": audio, "sampling_rate": 16000}, generate_kwargs=kwargs)["text"].strip() if len(audio) else ""
            reply = {"text": text}
        except Exception as e:  # report and keep serving
            reply = {"error": f"{type(e).__name__}: {e}"}
        sys.stdout.write(json.dumps(reply) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
