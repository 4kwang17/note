"""Manual GPU swap check: time four languages in one voice, including an English reload. Save the WAVs and print what Whisper heard.

    .venv/bin/python test_languages.py arona
"""
from __future__ import annotations

import base64
import os
import sys
import time

from server import ENGLISH, ENGLISH_ENGINE, HERE, QWEN_ENGINE, STT_ENGINE, VOICES, synth, wav_bytes

SENTENCES = {"en": "The library opens at nine.", "ja": "図書館は九時に開きます。", "ko": "도서관은 아홉 시에 문을 엽니다.", "zh": "图书馆上午九点开门。"}


def main() -> None:
    os.environ["HF_HUB_OFFLINE"] = "1"
    voice = sys.argv[1] if len(sys.argv) > 1 else "arona"
    if voice not in VOICES:
        sys.exit(f"Voice {voice!r} is not installed.")
    for lang in ("en", "ja", "ko", "en", "zh"):
        text = SENTENCES[lang]
        start = time.monotonic()
        rate, samples = synth(voice, text, 1.0, lang)
        elapsed = time.monotonic() - start
        if lang != "en" or ENGLISH:
            other = QWEN_ENGINE if lang == "en" else ENGLISH_ENGINE
            assert other.proc is None, f"{other.cmd} still running"
            active = ENGLISH_ENGINE if lang == "en" else QWEN_ENGINE
            assert active.proc is not None and active.proc.poll() is None, f"{lang} should use {active.cmd}"
        path = HERE / f"test-{voice}-{lang}.wav"
        path.write_bytes(wav_bytes(rate, samples))
        heard = STT_ENGINE.call({"audio": base64.b64encode(samples.tobytes()).decode(), "rate": rate, "lang": lang})
        print(f"{path.name} ({elapsed:.1f} s to synthesise)\n  Text:    {text}\n  Whisper: {heard['text']}", flush=True)


if __name__ == "__main__":
    main()
