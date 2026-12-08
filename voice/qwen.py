"""Japanese, Korean and Chinese in the character's voice with Qwen3-TTS, one JSON line each way as in english.py.

    in:  {"text": "...", "lang": "ja" | "ko" | "zh", "ref": "<reference .wav path>", "ref_text": "...", "speed": 1.0}
    out: {"rate": 24000, "audio": "<base64 float32 samples>"} or {"error": "..."}
"""
from __future__ import annotations

import base64
import json
import os
import sys
import traceback

import voice_device  # before torch

MODEL = "Qwen/Qwen3-TTS-12Hz-1.7B-Base"
# The Japanese transcript helps Japanese and Korean, but carries the reference's accent into Chinese.
LANGUAGES = {"ja": ("Japanese", "icl"), "ko": ("Korean", "icl"), "zh": ("Chinese", "voice-only")}


def load():
    os.environ["HF_HUB_OFFLINE"] = "1"
    try:
        import torch
        from qwen_tts import Qwen3TTSModel
    except ImportError as e:
        raise RuntimeError(f"Qwen3-TTS is unavailable ({e}). Follow the Qwen3-TTS setup in voice/README.md.") from e

    device = voice_device.pick()
    dtype = {"cuda": torch.bfloat16, "mps": torch.float16}.get(device, torch.float32)
    return Qwen3TTSModel.from_pretrained(MODEL, device_map="cuda:0" if device == "cuda" else device, dtype=dtype, attn_implementation="sdpa", local_files_only=True)


def main() -> None:
    out = sys.stdout
    sys.stdout = sys.stderr  # libraries print; keep stdout for replies
    model = None
    prompts = {}
    for line in sys.stdin:
        try:
            req = json.loads(line)
            language, mode = LANGUAGES[req["lang"]]
            if model is None:
                model = load()
            key = (req["ref"], mode)
            if key not in prompts:
                args = {"ref_text": req["ref_text"]} if mode == "icl" else {"x_vector_only_mode": True}
                prompts[key] = model.create_voice_clone_prompt(ref_audio=req["ref"], **args)
            wavs, rate = model.generate_voice_clone(text=req["text"], language=language, voice_clone_prompt=prompts[key])
            audio = wavs[0]
            speed = float(req.get("speed", 1.0))
            if speed != 1.0:
                import librosa
                audio = librosa.effects.time_stretch(audio, rate=speed)
            reply = {"rate": rate, "audio": base64.b64encode(audio.astype("float32").tobytes()).decode()}
        except Exception as e:
            traceback.print_exc()
            reply = {"error": str(e) or type(e).__name__}
        out.write(json.dumps(reply) + "\n")
        out.flush()


if __name__ == "__main__":
    main()
