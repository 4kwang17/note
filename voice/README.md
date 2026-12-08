# Notes' voice server

Optional local server for the Notes app: it reads pages aloud (🔊) in Blue Archive characters' voices (about 90,
including Arona), a dedicated Arona model or KonoSuba's Megumin, in English, Korean, Japanese and Chinese, and turns speech into text for
dictation (🎤, Whisper). Notes starts it in the background when it opens and stops it when Notes quits. It's the only voice Notes reads
with (Arona unless another is chosen): its voices load for about 45 seconds after it starts, and new speech waits for them. Saved speech can play immediately.

English has two stages.
1. **Kokoro-82M v1.0** speaks the English sentence. Its voice is a blend of `af_heart` (American) and `jf_alpha`
   (Japanese) that sets the accent; the words are always English phonemes.
2. **Seed-VC v2** (timbre-only conversion) turns that into the character's voice. It copies the voice from a ~9 s
   reference clip of the character speaking Japanese, which the character's own VITS model records once into `refs/`.

Japanese, Korean and Chinese use **Qwen3-TTS** with the same reference clip. Japanese and Korean use the clip and its Japanese transcript
(in-context learning). Chinese uses just the speaker embedding to keep the reference's accent out of the Mandarin.
Qwen loads from the local model cache and reuses clone prompts while its process is running.

On the RTX 5070 Laptop, the English process uses 3.47 GiB and Qwen peaks at 4.4 GiB. Together they exceed the 7.53 GiB
available. When a request switches between them, the server waits for the current sentence to finish, terminates that
process and waits for it to exit before starting the other. The Japanese VITS engine (0.44 GiB) and Whisper (1.0 GiB
after dictation) can stay loaded alongside either. A mixed-language run peaked at 6.35 GiB with 5–9 s per switch on
that machine. The initial English warm-up still runs when Notes starts.

Notes groups words by language within each sentence. If missing speech needs both engines, it generates all remaining
runs for the current run’s engine first, then the other engine. Playback always follows page order. With one engine it
fetches only the next three runs. **Prepare audio** in ▾ beside 🔊 fills the whole page ahead of time, English first.
The bar shows progress. **Cancel** stops further requests and keeps completed audio.

Reading and preparation save WAVs in `<NOTES_HOME>/voice-cache/`. Each filename is a SHA-256 digest of the cache
version, voice, language, speed, English accent (empty for other languages) and spoken text. Settings changes and
edits can reuse matching audio, including after a restart with the voice program offline. Notes keeps up to 1 GiB,
evicting least recently used files first. **Settings → Voice → Saved audio** shows the size and **Clear** removes it.

Measured on English lesson sentences: Whisper transcribes the output with ~5% word error rate (the old katakana approach was
mostly unintelligible), and CAM++ speaker similarity to the character is ~0.75-0.8 (plain Kokoro: ~0.2). On the RTX
5070 a sentence takes about half its playback time to generate.

The character models are fan-made from game/anime voice lines. Use them privately on your own computer/Wi-Fi only;
don't redistribute them or expose this server to the internet.

## Setup (once)

In Notes, open **Settings → Voice** and choose **Set up**. It runs the steps below itself (on Windows, macOS and Linux), shows
each one and writes their output to `voice-setup.log` in the Notes data folder: it uses `uv` from the computer or installs it
into `voice/.uv/`, makes `.venv` with Python 3.11, installs PyTorch (the CUDA 12.8 build when `nvidia-smi` answers, else the
standard build), `requirements.txt`, then Qwen3-TTS, and runs `download.py`. Until it
finishes, `.venv/setup-unfinished` tells Notes the environment isn't ready; choosing **Try again** picks up where it stopped.

By hand, from `voice/` (on Windows use `.venv/Scripts/python.exe` in place of `.venv/bin/python`):

```sh
uv venv --python 3.11 .venv
uv pip install --python .venv/bin/python torch torchaudio --index-url https://download.pytorch.org/whl/cu128   # without an NVIDIA GPU, drop --index-url
uv pip install --python .venv/bin/python -r requirements.txt
```

### Qwen3-TTS setup

Then install Qwen3-TTS in the same environment (without its own pinned requirements) and download the models:

```sh
uv pip install --python .venv/bin/python --no-deps qwen-tts==0.1.1 accelerate==1.12.0 sox onnxruntime
.venv/bin/python download.py
```

`download.py` installs the character models and caches the English models, Whisper and `Qwen/Qwen3-TTS-12Hz-1.7B-Base`, including its speech tokenizer. Qwen uses
`HF_HUB_OFFLINE=1`. To check one character after setup, run `.venv/bin/python test_languages.py arona`.
It runs English, Japanese, Korean, English again and Chinese, times synthesis across swaps, saves each language's WAV and prints what Whisper heard. To sample four different voices in English or Japanese, run `test_voices.py` or `test_voices.py ja` with the same Python.

### Where the models run

`voice_device.py` puts every model on an NVIDIA GPU (CUDA), else Apple silicon's GPU (MPS, in half precision, with the few
operations Metal lacks on the CPU), else the CPU; `NOTES_VOICE_DEVICE=cuda|mps|cpu` picks one. On an M1 Pro, MPS reads a
4-second English sentence in 11.5 s (CPU 17.4 s), Korean in 11.9 s (39.9 s) and Japanese in 7.8 s (21.2 s), with Whisper
hearing the same words; a CPU-only machine works but is several times slower than that.

## Run

Once set up, Notes starts the server in the background as its own child process with `--pipe` when the app opens.
Requests go in on stdin and replies come out on stdout (see the top of `server.py`), so no port is opened and it works
without a network. It exits when Notes quits (its messages go to `voice.log` in the Notes data folder). To run it on its own, over HTTP:

```sh
.venv/Scripts/python server.py        # http://127.0.0.1:8765/
```

It prints "English voices ready." after ~30 s (loading Kokoro and Seed-VC); on the first run it then records the
reference clips (~15 s).

- `GET /voices` lists the voices; `GET /tts?voice=<id>&text=...&speed=1` returns a WAV.
- `POST /stt?lang=en` with a 16-bit WAV in the body returns `{"text": ...}`: speech to text for Notes' dictation, by
  Whisper (`stt.py`, `openai/whisper-small` from the Hugging Face cache; `STUDY_STT_MODEL` picks another). Leave out
  `lang` to detect the language. `GET /stt` loads the model (~20 s the first time, then about 1 s per sentence).
- `&accent=0..1` sets the English accent: 0 American, 0.45 slight Japanese (default), 0.6 Japanese, 1 strong Japanese. The
  site's Accent menu (shown for character voices) sends this. Whisper understands 0-0.6 equally well (~2% word
  errors on lesson sentences); at 1 about 10% of words are misheard.
- `&lang=en|ko|ja|zh` selects the reading language (default `en`). Notes detects it per word or uses **Reading language** in **Settings → Voice**.
- To replace `refs/<id>.wav`, use a clean clip of the character speaking `REFERENCE_LINE` from `server.py` and restart. Japanese and Korean use that transcript. Clear saved audio after replacing a clip to regenerate it.

| Model | Source | Used for |
|---|---|---|
| Kokoro-82M v1.0 (`af_heart` + `jf_alpha`) | `hexgrad/Kokoro-82M` | English speech (all character voices) |
| Seed-VC v2 (`cfm_small`) | `Plachtaa/seed-vc` (archived Nov 2025; latest release) | Voice conversion to the character |
| Qwen3-TTS 12Hz 1.7B Base | `Qwen/Qwen3-TTS-12Hz-1.7B-Base` | Japanese, Korean and Chinese speech (`qwen.py`) |
| Blue Archive (VITS2) | `ORI-Muchim/BlueArchiveTTS` (HF Space) | `ba-<name>` reference clips, English fallback |
| Arona (MS-iSTFT-VITS) | `project-ori/AronaTTS` (HF Space) | `arona` reference clip, English fallback |
| Megumin (VITS fine-tune) | `DogeLord/megumin-VITS` + `Plachtaa/VITS-fast-fine-tuning` code | `megumin` reference clip, English fallback |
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
