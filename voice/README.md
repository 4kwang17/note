# Notes' voice server

Optional local server for the Notes app: it reads pages aloud (🔊) in Blue Archive characters' voices (about 90,
including Arona), a dedicated Arona model or KonoSuba's Megumin, in natural English, and turns speech into text for
dictation (🎤, Whisper). Notes starts it when it's needed and stops it when Notes quits; without it, Notes reads with the
computer's own voice.

Websites in `WEBPAGE/` in the Notes folder can use it too, over HTTP: the study site adds these voices
to its lesson "Listen" picker. When this server isn't running, the site uses Kokoro in the browser only.

How it works: the character models only speak Japanese, so they are not used to read lessons directly.
1. **Kokoro-82M v1.0** speaks the English sentence. Its voice is a blend of `af_heart` (American) and `jf_alpha`
   (Japanese) that sets the accent; the words are always English phonemes.
2. **Seed-VC v2** (timbre-only conversion) turns that into the character's voice. It copies the voice from a ~9 s
   reference clip of the character speaking Japanese, which the character's own VITS model records once into `refs/`.

Measured on lesson sentences: Whisper transcribes the output with ~5% word error rate (the old katakana approach was
mostly unintelligible), and CAM++ speaker similarity to the character is ~0.75-0.8 (plain Kokoro: ~0.2). On the RTX
5070 a sentence takes about half its playback time to generate.

The character models are fan-made from game/anime voice lines. Use them privately on your own computer/Wi-Fi only;
don't redistribute them or expose this server to the internet.

## Setup (Windows, once)

```sh
cd voice
uv venv --python 3.11 .venv
uv pip install --python .venv/Scripts/python.exe torch torchaudio --index-url https://download.pytorch.org/whl/cu128
uv pip install --python .venv/Scripts/python.exe numpy scipy librosa numba unidecode pyopenjtalk-plus jaconv jamo ko_pron cn2an pypinyin jieba eng_to_ipa inflect e2k huggingface_hub soundfile regex indic_transliteration num_thai "kokoro>=0.9" "misaki[en]" munch einops pydub hydra-core pyyaml "transformers>=4.46,<5" matplotlib
.venv/Scripts/python download.py      # ~3 GB: character models into models/, Seed-VC code + checkpoints, Kokoro, HuBERT, BigVGAN
.venv/Scripts/python test_voices.py   # 4 voices in English -> test-*-en.wav  (add `ja` for the Japanese models)
```

Without an NVIDIA GPU, install the CPU torch build instead (drop `--index-url`); it works but is several times slower.

## Run

Notes starts this when you read a page aloud or dictate, once `.venv` exists, as its own child process with `--pipe`:
requests go in on stdin and replies come out on stdout (see the top of `server.py`), so no port is opened and it works
without a network. It exits when Notes quits (its messages go to `voice.log` in the Notes data folder). The study site's `python serve.py` (in `WEBPAGE/study-site/`)
starts it too when it isn't running (output in `voice/server.log`; `--no-voice` skips it); it finds this folder in the
folders above the site, or by `NOTES_VOICE_DIR`. To run it on its own (for example with the site's `npm run dev`, which
forwards `/voice/*` here but doesn't start it):

```sh
.venv/Scripts/python server.py        # http://127.0.0.1:8765/
```

It prints "English voices ready." after ~30 s (loading Kokoro and Seed-VC); on the first run it then records the
reference clips (~15 s).

- `GET /voices` lists the voices; `GET /tts?voice=<id>&text=...&speed=1` returns a WAV.
- `POST /stt?lang=en` with a 16-bit WAV in the body returns `{"text": ...}`: speech to text for Notes' dictation, by
  Whisper (`stt.py`, `openai/whisper-small` from the Hugging Face cache; `STUDY_STT_MODEL` picks another). Leave out
  `lang` to detect the language. `GET /stt` loads the model (~20 s the first time, then about 1 s per sentence).
- `&accent=0..1` sets the accent: 0 American, 0.45 slight Japanese (default), 0.6 Japanese, 1 strong Japanese. The
  site's Accent menu (shown for character voices) sends this. Whisper understands 0-0.6 equally well (~2% word
  errors on lesson sentences); at 1 about 10% of words are misheard.
- `&lang=ja` has the character's own model read Japanese text instead.
- To change a character's voice, replace `refs/<id>.wav` with a clean 5-10 s clip of them (any language) and restart.

| Model | Source | Used for |
|---|---|---|
| Kokoro-82M v1.0 (`af_heart` + `jf_alpha`) | `hexgrad/Kokoro-82M` | English speech (all character voices) |
| Seed-VC v2 (`cfm_small`) | `Plachtaa/seed-vc` (archived Nov 2025; latest release) | Voice conversion to the character |
| Blue Archive (VITS2) | `ORI-Muchim/BlueArchiveTTS` (HF Space) | `ba-<name>` reference clips, `lang=ja` |
| Arona (MS-iSTFT-VITS) | `project-ori/AronaTTS` (HF Space) | `arona` reference clip, `lang=ja` |
| Megumin (VITS fine-tune) | `DogeLord/megumin-VITS` + `Plachtaa/VITS-fast-fine-tuning` code | `megumin` reference clip, `lang=ja` |
| Whisper small | `openai/whisper-small` | Dictation (`POST /stt`) |

## How it's built

Character voices read English as: Kokoro (Python) speaks the sentence with a weighted blend of `af_heart` and
`jf_alpha` (the `accent` setting, 0 American .. 1 Japanese, default 0.45), then Seed-VC v2 timbre-only conversion
(`voice/english.py`) copies the voice from `voice/refs/<id>.wav`, a Japanese clip that the character's own VITS model
(`voice/engine.py`) records once. Do not feed English to the VITS models: they are Japanese-only, and the katakana route
(`voice/katakana.py`, only a fallback when Seed-VC is missing) was unintelligible (Whisper WER ~1.0 vs ~0.05 now).
`engine.py` never edits downloaded code; it stubs training-only imports (`monotonic_align`, `g2pk2`), aliases
`scipy.signal.kaiser`, and moves the Blue Archive model's PQMF filters to the GPU. `english.py` reimplements Seed-VC's
`convert_voice_with_streaming` (convert_style=False path) on arrays with cached reference features; the wrapper's own
`convert_timbre` is stale (passes a float where v2's CFM wants `[intelligibility, similarity]` CFG rates).
The character models are fan-made from game/anime voice lines: private local use only.

Dictation: `POST /stt` runs Whisper in `stt.py`, a model process like `engine.py` (JSON lines on stdin/stdout,
audio as base64 float32, resampled to 16 kHz).
