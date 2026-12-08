"""Download the character voice models into voice/models/ and the English pipeline's models (Kokoro, Seed-VC v2, HuBERT,
BigVGAN) and Qwen3-TTS for Japanese, Korean and Chinese into the Hugging Face cache (run once).

    .venv/Scripts/python download.py

Fan-made models trained on game/anime voice lines: for private, local, non-commercial use only. Don't redistribute them
or expose the voice server to the internet.
"""
from __future__ import annotations

import io
import shutil
import subprocess
import urllib.request
import zipfile
from pathlib import Path

from huggingface_hub import hf_hub_download, snapshot_download

MODELS = Path(__file__).resolve().parent / "models"
SKIP = ["*.gif", "*.png", "*.md", ".gitattributes", "app.py", "*requirements.txt"]


def github_code(repo: str, dest: Path, keep) -> None:
    """Unpack the top-level entries named in `keep` (a set, or a test of a name) from a GitHub repo's main branch into dest."""
    url = f"https://github.com/{repo}/archive/refs/heads/main.zip"
    with urllib.request.urlopen(url) as r:
        z = zipfile.ZipFile(io.BytesIO(r.read()))
    root = z.namelist()[0]
    for name in z.namelist():
        rel = name[len(root):]
        top = rel.split("/")[0]
        if rel and not name.endswith("/") and (keep(top, rel) if callable(keep) else top in keep):
            out = dest / rel
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_bytes(z.read(name))


def main() -> None:
    MODELS.mkdir(exist_ok=True)

    # Blue Archive: one VITS2 model, ~90 Japanese character voices (Arona, Aris, Hoshino, ...)
    print("Blue Archive (ORI-Muchim/BlueArchiveTTS) ...")
    snapshot_download("ORI-Muchim/BlueArchiveTTS", repo_type="space", local_dir=MODELS / "bluearchive", ignore_patterns=SKIP)

    # Arona: a dedicated MS-iSTFT-VITS model (clearer than Arona inside the multi-speaker model)
    print("Arona (project-ori/AronaTTS) ...")
    snapshot_download("project-ori/AronaTTS", repo_type="space", local_dir=MODELS / "arona", ignore_patterns=SKIP)

    # Megumin: weights fine-tuned with VITS-fast-fine-tuning; the inference code comes from that project
    print("Megumin (DogeLord/megumin-VITS + Plachtaa/VITS-fast-fine-tuning code) ...")
    meg = MODELS / "megumin"
    if not (meg / "models.py").exists():
        github_code("Plachtaa/VITS-fast-fine-tuning", meg, {"models.py", "modules.py", "attentions.py", "commons.py", "transforms.py", "utils.py", "mel_processing.py", "text", "monotonic_align"})
    for f in ["G_latest.pth", "finetune_speaker.json"]:
        if not (meg / f).exists():
            shutil.copy(hf_hub_download("DogeLord/megumin-VITS", f), meg / f)

    # English: Kokoro speaks the text, Seed-VC converts it to the character's voice (the Japanese models above only
    # make the short reference clip that Seed-VC copies the timbre from)
    print("Kokoro-82M ...")
    snapshot_download("hexgrad/Kokoro-82M", allow_patterns=["config.json", "kokoro-v1_0.pth", "voices/af_heart.pt", "voices/jf_alpha.pt"])
    print("Seed-VC v2 (Plachtaa/seed-vc code + checkpoints, HuBERT, Whisper tokenizer, BigVGAN, CAM++) ...")
    svc = MODELS / "seed-vc"
    if not (svc / "modules" / "v2" / "vc_wrapper.py").exists() and not shutil.which("git"):  # no git: the whole repo's zip, code kept
        github_code("Plachtaa/seed-vc", svc, lambda top, rel: top in {"modules", "configs", "LICENSE"} or ("/" not in rel and rel.endswith(".py")))
    if not (svc / "modules" / "v2" / "vc_wrapper.py").exists():  # the repo is large (example audio): sparse clone of the code
        shutil.rmtree(svc, ignore_errors=True)
        subprocess.run(["git", "clone", "-q", "--depth", "1", "--filter=blob:none", "--no-checkout", "https://github.com/Plachtaa/seed-vc", str(svc)], check=True)
        subprocess.run(["git", "-C", str(svc), "sparse-checkout", "set", "--no-cone", "/*.py", "/modules/", "/configs/", "/LICENSE"], check=True)
        subprocess.run(["git", "-C", str(svc), "checkout", "-q"], check=True)
    ckpt = svc / "checkpoints"  # where seed-vc's hf_utils looks
    for repo, f in [("Plachta/Seed-VC", "v2/cfm_small.pth"), ("Plachta/Seed-VC", "v2/ar_base.pth"),
                    ("Plachta/ASTRAL-quantization", "bsq32/bsq32_light.pth"), ("Plachta/ASTRAL-quantization", "bsq2048/bsq2048_light.pth"),
                    ("funasr/campplus", "campplus_cn_common.bin")]:
        hf_hub_download(repo, f, cache_dir=ckpt)
    snapshot_download("facebook/hubert-large-ll60k", allow_patterns=["*.json", "*.bin", "*.safetensors"])
    snapshot_download("openai/whisper-small", allow_patterns=["*.json", "*.txt", "model.safetensors"])  # the tokenizer for Seed-VC, the weights for dictation
    snapshot_download("nvidia/bigvgan_v2_22khz_80band_256x", allow_patterns=["config.json", "bigvgan_generator.pt"])
    print("Qwen3-TTS (Japanese, Korean and Chinese) ...")
    snapshot_download("Qwen/Qwen3-TTS-12Hz-1.7B-Base", allow_patterns=["*.json", "*.txt", "*.safetensors"])
    print("done:", MODELS)


if __name__ == "__main__":
    main()
