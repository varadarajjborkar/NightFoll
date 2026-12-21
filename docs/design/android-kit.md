# Android kit: NightFoll standalone on the phone (parked list)

Status: parked, to be engineered after the macOS and Windows kits. This file collects the points to test and build when we get there. The current phone path (Mac drives the phone over adb, the project notes) is a development harness; the phase 1 app plan is `docs/design/android-app-phase1.md`.

## Goal

Everything on the phone: microphone and speech to text, the planner (Underdog-Poodle-4B with our LoRA, the same planner as the other kits), the grounder, the agent loop and the executor. No laptop, no cloud. NightFoll for Android controls only the phone, and nobody has to say "on my phone".

## Points to test and build

1. **Control without adb.**
   - An AccessibilityService in our own app: tree reads, gestures, global actions.
   - Phase 1 in the design above.
   - Today's uiautomator tree read takes about 6 s on a playing video and misses nodes. An in-process accessibility read should be far cheaper. That also unblocks the phone screen digest, which was skipped because the tree read was too slow.
2. **Planner on the phone GPU (Vulkan).**
   - Q4 is about 2.8 GB, so it needs a phone with 8 GB or more of RAM.
   - Measure decode tokens per second, prefill, and peak RAM.
3. **NPU for reading the prompt, GPU for writing.**
   - Check the vendor paths: Qualcomm QNN or Hexagon, MediaTek NeuroPilot, Samsung Exynos NPU.
   - Fall back to the GPU when no supported NPU is present.
4. **Prompt caching and the screen digest,** as on the Mac: a stable prefix cached once, and only the digest plus the request read per turn. The mac-local benchmarks will show how much this saves.
5. **The grounder:** Holo-3.1 0.8B on the phone, used only when the accessibility tree has no matching element. Measure milliseconds per click and precision on phone screenshots.
6. **Speech:** Parakeet through sherpa-onnx on Android (CPU or NNAPI). Check whether endpointing and smart-turn behave the same as on the Mac.
9. **Cold start and memory:**
   - A bounded memory budget, and unloading when Android asks.
   - Model downloads over Wi-Fi, resumable, each checked with SHA-256.
10. **Safety on the phone:** the protected-surface list (Settings, payments, account screens), confirmation for risky actions, and never raising volume or unmuting in tests.
11. **Test hardware:** the current test phone is a Galaxy M13 (SM-M135FU, about 4 to 6 GB RAM, Mali GPU, no Hexagon NPU). It is likely too small to run Poodle-4B at a useful speed. Benchmark it to know, and plan for a stronger test phone (8 GB or more, a recent Snapdragon) for the real kit.

## References

- llama.cpp Vulkan backend; sherpa-onnx Android; the Android AccessibilityService documentation.
