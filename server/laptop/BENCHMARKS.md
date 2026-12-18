# Laptop model host benchmarks (RTX 4060 Laptop 8 GB, 2026-12-19)

Setup: llama.cpp b13435 (Windows CUDA 12.4 build), driver 596.08, `-ngl 999 -fa on -ctk q8_0 -ctv q8_0 --jinja`, one slot, thinking disabled through the chat template. Client is the Mac over WiFi on the same LAN; times are wall clock per request including network. Tool: `server/laptop/bench.py`. Raw logs are in `~/nightfoll-data/ws-model-host/` on the Mac.

Models (sha256 in `models.manifest.json`):
- `holo`: Hcompany Holo-3.1-4B, Q4_K_M (3.07 GB) + mmproj f16 (0.67 GB), from `mradermacher/Holo-3.1-4B-GGUF`.
- `qwen`: Qwen3.5-4B Q4_K_M (2.74 GB), text only, from `unsloth/Qwen3.5-4B-GGUF`.

## Configurations

| Config | Servers | VRAM used (of 8188 MiB) | Headroom | Host RAM (working set) |
|---|---|---|---|---|
| single | holo on 8081 (ctx 12288), serves planner and grounder | 3.9 GB (48%) | 52% | 1.3 to 1.8 GB (peak 2.7 GB while loading) |
| dual | qwen on 8080 (ctx 6144) + holo on 8081 (ctx 8192) | 6.8 to 6.9 GB (83 to 84%) | 16% | about 1.4 GB total |

Both fit; dual has about 1.3 GB left for the Windows desktop, so keep other GPU users off. Available RAM on the laptop is the constraint, not VRAM: startup guard is 1.8 GB available (`$MinFreeRamGB`), with a 10 minute wait loop.

## Grounding (click lands inside the target box)

Holo-3.1-4B, thinking off, temperature 0, output normalized to [0,1000]. Cases: 12 labelled elements on a real Windows 1920x1200 desktop screenshot, plus a ScreenSpot-v2 desktop sample (12 Windows + 12 macOS, seed 7).

| Image tokens | Set | Width | Hits | Wall p50 | Wall p95 |
|---|---|---|---|---|---|
| default (about 600 to 1000) | own Windows desktop | 960 | 10/12 | 0.92 s | n/a |
| default | own Windows desktop | 1280 | 12/12 | 1.40 s | n/a |
| default | ScreenSpot-v2 sample | 960 | 20/24 | 0.93 s | n/a |
| default | ScreenSpot-v2 sample | 1280 | 21/24 | 0.98 s | n/a |
| `--image-min-tokens 1024` | own Windows desktop | 960 | 12/12 | 1.48 s | 1.67 s |
| `--image-min-tokens 1024` | own Windows desktop | 1280 | 12/12 | 1.37 s | 1.98 s |
| `--image-min-tokens 1024` | ScreenSpot-v2 sample | 960 | 24/24 | 1.51 s | 1.67 s |
| `--image-min-tokens 1024` | ScreenSpot-v2 sample | 1280 | 24/24 | 1.52 s | 1.98 s |
| 1024, dual config | ScreenSpot-v2 sample | 960 | 24/24 | 1.39 s | 1.60 s |
| 1024, dual config | ScreenSpot-v2 sample | 1280 | 24/24 | 1.40 s | 2.03 s |

Reading: the minimum of 1024 image tokens (H Company's advice) costs about 0.5 s per click and takes accuracy from 20 to 21 of 24 up to 24 of 24, so it is the default. With it, 960 and 1280 px cost the same (images are padded up to about 1100 tokens), so send 960 px and save bandwidth. Prefill is about 1100 tok/s. Small samples: treat as indicative, not a benchmark.

## Planning (tool calling with the full `spec/tools.json`, v0.2.0, 50 tools, 4338 prompt tokens, thinking off)

10 voice commands x 3 repeats, temperature 0, `cache_prompt` on.

| Planner | Tool-name match | Cold first request | Warm p50 | Warm p95 | Decode tok/s | TTFT cold prefix / warm prefix |
|---|---|---|---|---|---|---|
| Qwen3.5-4B (dual, port 8080) | 30/30 | 3.7 to 3.8 s | 0.65 to 0.71 s | 0.90 s | 50 to 55 | 0.52 s / 0.24 s |
| Holo-3.1-4B (single, port 8081) | 24/30 | 3.6 s | 0.79 s | 1.30 s | 45 | 0.53 s / 0.29 s |

Holo misses were mostly valid alternatives (`screen_capture` for "take a screenshot") but also real errors ("show me the bluetooth settings" became `system_get_toggle`). Qwen3.5-4B got every tool and argument shape right on this suite, so it is the better planner when VRAM allows.

Prompt caching: the repeated 4320-token schema prefix is reused (`cache_n` 4320, only about 15 new tokens prefilled per request), which is why warm requests take 0.5 to 0.8 s instead of 3.7 s. `--cache-reuse` is disabled by llama.cpp for both models (multimodal and hybrid architectures), but the plain slot prefix cache works because the system prompt and tools come first. Keep them byte identical and put the user text last. The first request after a server start pays about 3.7 s; send a warm-up request on agent launch.

## Recommendation

- Run `dual` while the agent is in use (planner 0.7 s warm, grounder 1.4 s, both fit with 16% headroom).
- Use `single` (Holo plans and grounds, 0.8 s warm planning, 52% VRAM headroom) when RAM or VRAM is needed by something else, and for training windows (stop the host entirely: `nf-serve.ps1 -Action stop`).
- The logon task starts `single`. Switch by creating a task with `-Config dual` or editing `install-task.ps1 -Config dual`.
- Not run: the loyal-6gb experiment (coordinator decision), and `--image-max-tokens` tuning.
