# STT benchmark results

Note (2026-12-21): Bark and Whisper were removed from the code and the scripts (listen session 1). Parakeet is the only engine. The rows below are the measurements that led to that choice.

Date 2026-12-18. Mac M1 16 GB, CPU 3 threads unless a row says MPS or Metal. Normaliser: Whisper English normaliser, aggregate WER (sum of errors over sum of reference words).

Test sets (audio stays in `~/nightfoll-data/voice`, only manifests are committed):
- Commands: 184 phrasings of the trial tasks, rendered with the macOS en_IN voices Aman, Rishi and Tara at three speaking rates, written to wav files (never played). Entity accuracy is the share of expected entities (app names, numbers, panes) present in the transcript.
- Indian English: 150 random clips (22.5 min) of the Monsoon en-IN open test set (CC BY 4.0, 1,444 speakers). Svarah is gated on Hugging Face and needs the user to request access; Monsoon is the open substitute.
- The synthetic commands are a proxy. The real check is the user's own voice: run `evals/stt/record_user.py` and then `bench.py --set user`.

## Results

"+lex" applies the vocabulary snapping from `nf-voice` (installed app names and panes, see below). Latency is end of audio to final text for one short command. The Mac was shared with other heavy jobs during most runs (load average 5 to 30), which inflates every latency; the unloaded figure is given where one run happened on a quieter machine.

| Engine | Cmd WER | Cmd WER +lex | Entity acc (+lex) | Indian WER (150) | Indian WER (first 60) | Latency p50 / p95 (ms) | Peak RAM |
|---|---|---|---|---|---|---|---|
| Bark 3.0 Pro bf16 (PyTorch, MPS) | 5.8% | 4.7% | 93.8% (96.6%) | 5.0% | 5.1% | 204 / 453 | 1.4 GB (3.3 GB on long clips) |
| Parakeet-TDT-0.6b-v3 int8 (sherpa-onnx, CPU) | 6.8% | 5.3% | 92.2% (96.0%) | 6.4% | 5.6% | 60 / 126 unloaded, 127 / 193 loaded | 1.1 to 1.6 GB |
| Parakeet-TDT-0.6b-v2 int8 (English only) | 7.1% | 6.7% | 92.9% (94.6%) | 4.9% | 4.9% | 158 / 263 loaded | 1.3 to 1.7 GB |
| Bark 3.0 (163 MB package, PyTorch CPU fp32) | 7.8% | n/a | 92.9% | n/a | 5.6% | 533 / 828 | 4.3 GB, 36 s load |
| whisper.cpp large-v3-turbo q5 (Metal) | 4.4% | 3.5% | 95.1% (96.7%) | n/a | 6.1% | 3493 / 4058 loaded | 0.8 GB |
| whisper.cpp large-v3-turbo q5 with a vocabulary prompt | 4.2% | 3.5% | 95.1% (96.7%) | n/a | n/a | 2595 / 3678 loaded | 0.8 GB |
| whisper.cpp small.en q5 (Metal) | 7.8% | n/a | 94.6% | n/a | 10.5% | 561 / 770 | 0.5 GB |
| Moonshine streaming medium | 15.4% | n/a | 83.4% | 9.4% | 10.2% | 158 / 462 | 0.9 to 1.2 GB |
| Moonshine streaming small | 16.6% | n/a | 84.2% | 12.0% | 14.3% | 110 / 248 | 0.6 to 0.8 GB |
| Moonshine streaming tiny | 24.1% | n/a | 77.2% | 19.5% | 22.9% | 47 / 87 | 0.3 to 0.4 GB |
| Nemotron speech streaming 0.6b (160 ms, int8, sherpa-onnx) | 30.9% | n/a | 81.1% | not run | not run | 259 / 1159 | 1.2 GB |

Other measurements:
- Bark 3.0 Pro on MPS: fp16, fp32 and bf16 give the same accuracy; bf16 is the smallest (1.3 GB for short clips). On CPU fp32 it needs 4.3 GB and about 0.5 to 0.9 s per command.
- Bark 3.0 Pro on CPU and 3 threads reaches 5.8% on commands and 5.0% on the first 60 Indian clips, so the Windows CPU fallback matches the Mac accuracy.
- Not run: Kyutai STT (1B and 2.6B; heavy on a 16 GB Mac and already shown to be too large in the research note), FluidAudio CoreML Parakeet (Mac only), pipecat smart-turn (the crate uses a silence timer for now; the 8 MB model is downloaded for a later step). Silero VAD is in use.

## Vocabulary snapping

The executor knows the installed app names and settings panes. `nf-voice` replaces 1 to 3 word spans that are close (letter edit distance or a coarse phonetic key) to a lexicon entry, with guards against swallowing function words and a minimum length of 4 letters. On parakeet-v3 it lowered command WER from 6.8% to 5.3% and raised entity accuracy from 92.2% to 96.0%; on Bark Pro 5.8% to 4.7% and 93.8% to 96.6%; on Indian conversational speech it changed nothing for parakeet and +0.09 points for Bark Pro (one false snap in 150 clips). The lexicon used in the experiment is also the command vocabulary, so these gains are optimistic; re-measure with the user's recordings. Whisper prompting alone (a vocabulary prompt) gave 4.4% to 4.2%.

## Bark 3.0 and Bark 3.0 Pro (Loyal AI)

Both are CC BY-NC 4.0 fine-tunes of parakeet-tdt-0.6b-v3 (allowed now: experimental, non-commercial project). No ONNX or sherpa-onnx export is published and no streaming mode is documented.
- Mac: PyTorch on MPS works today (measured above). Core ML packages (Pro: encoder, decoder, joint; Bark 3.0: ANE and GPU encoders) and a native Swift/MLX loader are published but were not run here.
- Windows: PyTorch on CUDA (bf16) or CPU (fp32). The 4060 is reserved for model serving (about 6.5 GB of its 8 GB), so the Windows default is the CPU fp32 path.
- Bark 3.0 (163 MB) is a compressed container that is expanded to fp32 at load: 36 s load and 4.3 GB RAM, and it was less accurate than Pro on commands (7.8% vs 5.8%). It is not worth its footprint. Weights deleted.
- Consequence for the Rust crate: the sherpa-onnx path cannot load Bark. nf-voice therefore has an `SttBackend` trait with two implementations: the in-process sherpa-onnx Parakeet recognizer and `HttpBackend`, which talks to a loopback sidecar (`evals/stt/bark_server.py`, PyTorch on MPS, CUDA or CPU). The end to end path (VAD, turn logic, lexicon, sidecar) was run from wav files and gives correct finals. The follow-up that would remove the sidecar is exporting the Bark Pro encoder, decoder and joiner to ONNX in the sherpa-onnx NeMo transducer layout.

## Recommendation

- Primary: Bark 3.0 Pro bf16 behind `HttpBackend` (MPS on the Mac, CUDA or CPU fp32 on Windows) plus lexicon snapping. It has the best command accuracy of any engine that answers in about 0.2 s (4.7% WER, 96.6% entities) and matches the best Indian-English accuracy (5.0%, against 6.4% for Parakeet v3). It costs a Python sidecar (about 2 GB venv, 1.4 GB RAM on MPS) and a non-commercial licence.
- Fallback, always available: Parakeet-TDT-0.6b-v3 int8 through sherpa-onnx, in process, no Python, 60 to 130 ms, 5.3% command WER with the lexicon, 6.4% on Indian conversation. It is the default of the crate and the engine used when the sidecar is not reachable.
- Accuracy retry (not in the real-time path): whisper.cpp large-v3-turbo q5 reaches 3.5% command WER with the lexicon, the best measured, but needs 2.6 to 3.5 s on this Mac. Use it only on a low-confidence or failed parse, ideally on the GPU host. Parakeet reports a confidence in the crate (`Transcript::confidence`) that can trigger it.
- Dropped: Moonshine (all sizes), Nemotron streaming 160 ms, whisper small.en, Bark 3.0, Parakeet v2 (better Indian conversation than v3 by 1.5 points but worse on commands, and Bark Pro beats it on both). Weights deleted. Kept under `~/nightfoll-data/voice/models`: parakeet-v3-int8, bark-3.0-pro, whisper large-v3-turbo q5, Silero VAD, smart-turn v3.2 (2.3 GB total).

Open items: confirm the ranking on the user's own recordings (`record_user.py`), re-measure latency on a quiet machine, try Bark Pro Core ML on the Neural Engine, and decide whether the ONNX export is worth the effort.
