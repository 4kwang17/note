"""Which device the voice models run on: an NVIDIA GPU (CUDA), Apple silicon's GPU (MPS) or the CPU, and the half-precision
type it computes fast in. NOTES_VOICE_DEVICE=cuda|mps|cpu picks one. Import this before torch: the few operations MPS lacks
then run on the CPU instead of failing."""
from __future__ import annotations

import os

os.environ.setdefault("PYTORCH_ENABLE_MPS_FALLBACK", "1")


def pick() -> str:
    import torch

    want = os.environ.get("NOTES_VOICE_DEVICE", "").strip().lower()
    if want in ("cuda", "mps", "cpu"):
        return want
    if torch.cuda.is_available():
        return "cuda"
    if torch.backends.mps.is_available():
        return "mps"
    return "cpu"


def half(device: str):
    """float16 on a GPU, float32 on the CPU (where half precision is slower)."""
    import torch

    return torch.float16 if device in ("cuda", "mps") else torch.float32
