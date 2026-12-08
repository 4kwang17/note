"""One VITS model in its own process (each model ships its own models.py / text/ modules, which would clash if imported
together). The voice server starts it and talks to it over stdin/stdout:

    in:  one JSON line per request  {"text": "...", "speaker": 0, "speed": 1.0, "lang": "en" | "ja"}
    out: one JSON line per reply    {"rate": 44100, "audio": "<base64 float32 samples>"} or {"error": "..."}
"""
from __future__ import annotations

import base64
import inspect
import json
import logging
import sys
import traceback
import types
from pathlib import Path

import voice_device  # before torch

KINDS = {
    # name: (code dir, config, weights, how English text is fed to the model)
    "bluearchive": ("bluearchive", "saved_model/config.json", "saved_model/model.pth", "katakana"),
    "arona": ("arona", "pretrained_model/arona_ms_istft_vits.json", "pretrained_model/arona_ms_istft_vits.pth", "katakana-tagged"),
    "megumin": ("megumin", "finetune_speaker.json", "G_latest.pth", "english"),
}


def stub_training_only_modules() -> None:
    """The model code imports modules that inference never calls: monotonic_align (alignment search, used only in
    training; Megumin's copy is an uncompiled Cython extension) and g2pk2 (Korean, which these voices aren't fed)."""

    def unavailable(*_a, **_k):
        raise RuntimeError("not available for inference")

    align = types.ModuleType("monotonic_align")
    align.maximum_path = unavailable
    class G2p:  # Arona's Korean module builds one at import time; it is only ever called on Korean text
        __call__ = unavailable

    g2pk2 = types.ModuleType("g2pk2")
    g2pk2.G2p = G2p
    sys.modules.setdefault("monotonic_align", align)
    sys.modules.setdefault("g2pk2", g2pk2)

    import scipy.signal  # scipy.signal.kaiser moved to scipy.signal.windows (removed in SciPy 1.13)
    import scipy.signal.windows

    if not hasattr(scipy.signal, "kaiser"):
        scipy.signal.kaiser = scipy.signal.windows.kaiser


def main(kind: str) -> None:
    out = sys.stdout
    sys.stdout = sys.stderr  # the model code prints debug output; keep stdout for replies

    folder, config, weights, mode = KINDS[kind]
    root = Path(__file__).resolve().parent / "models" / folder
    sys.path.insert(0, str(root))
    sys.path.insert(1, str(Path(__file__).resolve().parent))
    stub_training_only_modules()

    import torch
    import commons
    import utils

    logging.getLogger().setLevel(logging.WARNING)  # some models' utils.py turn on DEBUG logging (very chatty numba output)
    logging.getLogger("numba").setLevel(logging.WARNING)
    from models import SynthesizerTrn
    import text as text_mod
    from text.symbols import symbols as default_symbols
    from katakana import to_katakana

    device = voice_device.pick()
    if "pqmf" in sys.modules:  # the Blue Archive copy of PQMF ignores its device argument (that Space ran on CPU only)
        pqmf = sys.modules["pqmf"].PQMF
        init = pqmf.__init__

        def init_on_device(self, dev, *a, **k):
            init(self, dev, *a, **k)
            self.to(dev)

        pqmf.__init__ = init_on_device
    hps = utils.get_hparams_from_file(str(root / config))
    symbols = list(hps.symbols) if "symbols" in hps.keys() else default_symbols
    mel = "use_mel_posterior_encoder" in hps.model.keys() and hps.model.use_mel_posterior_encoder
    hps.data.use_mel_posterior_encoder = bool(mel)
    net = SynthesizerTrn(len(symbols), 80 if mel else hps.data.filter_length // 2 + 1, hps.train.segment_size // hps.data.hop_length, n_speakers=hps.data.n_speakers, **hps.model)
    utils.load_checkpoint(str(root / weights), net, None)
    net.eval().to(device)

    takes_symbols = "symbols" in inspect.signature(text_mod.text_to_sequence).parameters

    def to_ids(s: str, japanese: bool) -> torch.LongTensor:
        if japanese:  # Japanese text as is (used for the reference clips the English pipeline copies the voice from)
            s = s if mode == "katakana" else f"[JA]{s}[JA]"
        elif mode == "katakana":
            s = to_katakana(s)
        elif mode == "katakana-tagged":  # this cleaner only reads text inside [JA]...[JA]
            s = f"[JA]{to_katakana(s)}[JA]"
        else:
            s = f"[EN]{s}[EN]"
        seq = text_mod.text_to_sequence(s, symbols, hps.data.text_cleaners) if takes_symbols else text_mod.text_to_sequence(s, hps.data.text_cleaners)
        if isinstance(seq, tuple):
            seq = seq[0]
        if hps.data.add_blank:
            seq = commons.intersperse(seq, 0)
        return torch.LongTensor(seq)

    print(f"[{kind}] loaded on {device}", file=sys.stderr, flush=True)
    for line in sys.stdin:
        try:
            req = json.loads(line)
            ids = to_ids(req["text"], req.get("lang") == "ja")
            with torch.no_grad():
                x = ids.unsqueeze(0).to(device)
                lengths = torch.LongTensor([ids.size(0)]).to(device)
                sid = torch.LongTensor([int(req.get("speaker", 0))]).to(device) if hps.data.n_speakers > 0 else None
                audio = net.infer(x, lengths, sid=sid, noise_scale=0.667, noise_scale_w=0.8, length_scale=1.0 / float(req.get("speed", 1.0)))[0][0, 0]
            samples = audio.data.cpu().float().numpy()
            reply = {"rate": hps.data.sampling_rate, "audio": base64.b64encode(samples.tobytes()).decode()}
        except Exception as e:  # report and keep serving
            traceback.print_exc()
            reply = {"error": f"{type(e).__name__}: {e}"}
        out.write(json.dumps(reply) + "\n")
        out.flush()


if __name__ == "__main__":
    main(sys.argv[1])
