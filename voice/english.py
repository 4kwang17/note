"""English in a character's voice, in its own process (started by server.py, same stdin/stdout protocol as engine.py):

    Kokoro-82M v1.0 (af_heart) speaks the English text with native pronunciation, then Seed-VC v2 converts only the
    timbre to the character's, copied from a short reference clip of the character speaking (voice/refs/*.wav).

    The accent is set by blending Kokoro's American voice with its Japanese one before speaking: 0 = American,
    1 = Japanese voice reading English phonemes (a Japanese-English accent; the words stay English).

    in:  {"text": "...", "ref": "<reference .wav path>", "speed": 1.0, "accent": 0.45}
    out: {"rate": 22050, "audio": "<base64 float32 samples>"} or {"error": "..."}
"""
from __future__ import annotations

import base64
import json
import logging
import os
import sys
import traceback
from pathlib import Path

HERE = Path(__file__).resolve().parent
SEED_VC = HERE / "models" / "seed-vc"

KOKORO_VOICE = "af_heart"  # the Kokoro-TTS Space default (American)
JAPANESE_VOICE = "jf_alpha"  # Kokoro's Japanese voice, blended in for the accent
DEFAULT_ACCENT = 0.45  # 0 = American; up to 0.6 Whisper understands it as well as 0, at 1 ~10% of words are misheard
DIFFUSION_STEPS = 25  # Seed-VC v2 default is 30; 25 sounds the same and is a bit faster
CFG_RATES = [0.7, 0.7]  # [intelligibility, similarity] guidance, the Seed-VC v2 defaults
MAX_REF_SECONDS = 10  # reference + sentence must fit Seed-VC's 30 s context (sentences are at most ~20 s)


def main() -> None:
    out = sys.stdout
    sys.stdout = sys.stderr  # libraries print; keep stdout for replies
    os.chdir(SEED_VC)  # seed-vc loads its configs and ./checkpoints relative to the working directory
    sys.path.insert(0, str(SEED_VC))

    import librosa
    import numpy as np
    import torch
    import yaml
    from hydra.utils import instantiate
    from kokoro import KPipeline
    from omegaconf import DictConfig

    logging.getLogger().setLevel(logging.WARNING)
    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    dtype = torch.float16 if device.type == "cuda" else torch.float32

    kokoro = KPipeline(lang_code="a", repo_id="hexgrad/Kokoro-82M", device=device.type)
    vc = instantiate(DictConfig(yaml.safe_load(open("configs/v2/vc_wrapper.yaml", encoding="utf-8"))))
    vc.load_checkpoints()
    vc.to(device).eval()
    sr = vc.sr  # 22050

    refs: dict[tuple[str, float], dict] = {}

    @torch.inference_mode()
    def reference(path: str) -> dict:
        """Seed-VC's features of a reference clip (computed once per clip)."""
        key = (path, os.path.getmtime(path))
        if key not in refs:
            wave = librosa.load(path, sr=sr)[0][: sr * MAX_REF_SECONDS]
            wave_16k = librosa.resample(wave, orig_sr=sr, target_sr=16000)
            w = torch.tensor(wave).unsqueeze(0).to(device)
            w16 = torch.tensor(wave_16k).unsqueeze(0).to(device)
            mel = vc.mel_fn(w)
            with torch.autocast(device_type=device.type, dtype=dtype):
                content = vc._process_content_features(w16, is_narrow=False)
                style = vc.compute_style(w16)
                prompt, _ = vc.cfm_length_regulator(content, ylens=torch.LongTensor([mel.size(2)]).to(device))
            refs[key] = {"mel": mel, "style": style, "prompt": prompt}
        return refs[key]

    @torch.inference_mode()
    def convert(src: np.ndarray, ref: dict) -> np.ndarray:
        """Seed-VC v2 timbre-only conversion: the convert_style=False path of VoiceConversionWrapper.convert_voice_with_streaming,
        on arrays, with the reference's features cached, and without chunking (one sentence fits the context)."""
        src_16k = librosa.resample(src, orig_sr=sr, target_sr=16000)
        w = torch.tensor(src).unsqueeze(0).to(device)
        w16 = torch.tensor(src_16k).unsqueeze(0).to(device)
        mel_len = vc.mel_fn(w).size(2)
        with torch.autocast(device_type=device.type, dtype=dtype):
            content = vc._process_content_features(w16, is_narrow=False)
        cond, _ = vc.cfm_length_regulator(content, ylens=torch.LongTensor([mel_len]).to(device))
        cat = torch.cat([ref["prompt"], cond], dim=1)
        with torch.autocast(device_type=device.type, dtype=torch.float32):  # Seed-VC runs the CFM in float32
            vc_mel = vc.cfm.inference(cat, torch.LongTensor([cat.size(1)]).to(device), ref["mel"], ref["style"], DIFFUSION_STEPS, inference_cfg_rate=CFG_RATES)
        vc_mel = vc_mel[:, :, ref["mel"].size(-1):]
        return vc.vocoder(vc_mel.float()).squeeze().float().cpu().numpy()

    american, japanese = kokoro.load_voice(KOKORO_VOICE), kokoro.load_voice(JAPANESE_VOICE)

    def speak(text: str, speed: float, accent: float) -> np.ndarray:
        a = max(0.0, min(1.0, accent))
        voice = (1 - a) * american + a * japanese
        parts = [r.audio.cpu().numpy() for r in kokoro(text, voice=voice, speed=speed) if r.audio is not None]
        if not parts:
            raise ValueError("nothing to say")
        return librosa.resample(np.concatenate(parts), orig_sr=24000, target_sr=sr)

    print(f"[english] Kokoro + Seed-VC v2 loaded on {device}", file=sys.stderr, flush=True)
    for line in sys.stdin:
        try:
            req = json.loads(line)
            audio = convert(speak(req["text"], float(req.get("speed", 1.0)), float(req.get("accent", DEFAULT_ACCENT))), reference(req["ref"]))
            reply = {"rate": sr, "audio": base64.b64encode(audio.astype(np.float32).tobytes()).decode()}
        except Exception as e:  # report and keep serving
            traceback.print_exc()
            reply = {"error": f"{type(e).__name__}: {e}"}
        out.write(json.dumps(reply) + "\n")
        out.flush()


if __name__ == "__main__":
    main()
