"""Smoke test: synthesise one sentence with a few voices and write test-<voice>-<lang>.wav next to this file.

    .venv/Scripts/python test_voices.py          # English (Kokoro + Seed-VC v2)
    .venv/Scripts/python test_voices.py ja       # Japanese (Qwen3-TTS with the character reference)
"""
from __future__ import annotations

import sys
import time
from pathlib import Path

from server import VOICES, synth, wav_bytes

HERE = Path(__file__).resolve().parent
lang = sys.argv[1] if len(sys.argv) > 1 else "en"
TEXT = {"en": "A deadlock happens when two processes wait on each other.", "ja": "先生、デッドロックは二つのプロセスがお互いを待つときに起きます。"}[lang]

for vid in ["arona", "megumin", "ba-arona", "ba-aris"]:
    if vid not in VOICES:
        print(f"{vid}: not installed")
        continue
    t = time.time()
    try:
        rate, samples = synth(vid, TEXT, 1.0, lang)
        (HERE / f"test-{vid}-{lang}.wav").write_bytes(wav_bytes(rate, samples))
        print(f"{vid}: ok, {len(samples) / rate:.1f}s of audio in {time.time() - t:.1f}s")
    except Exception as e:
        print(f"{vid}: FAILED {e}")
