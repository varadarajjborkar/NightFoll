# Grounding: test-time zoom, label quality and click snapping

Status: both splits done (test 500 rows, dev 520 rows, all four passes). Decision in section 8. Code: `evals/grounding_zoom/`, `agent/crates/nf-grounder`, `exec/mac/Sources/NFExecCore/Snap.swift`, `exec/win/src/snap.rs`. Raw outputs are in `~/nightfoll-data/grounding-zoom/out/` (not in git); `analyze.py` regenerates every number.

## 1. Question and answer

Grounder training is saturated on its data (continuation paired CI -3.8 to +0.2 points), so the remaining levers are at inference time and in the labels. Does zooming on a crop around the first click, snapping to accessibility controls, or fixing labels move click accuracy, and what do they cost?

Answers on the 500 GUIrilla test rows, base Holo-3.1-4B Q4_K_M served by llama.cpp on the laptop:

1. Zoom does not help on this serving path. Best fixed arm (z2) is 0.782 against 0.788 for one pass (paired -0.6 points, CI -2.7 to +1.5, McNemar p 0.71). Zoom 1/4 hurts (-4.4, p 0.002). Default stays off (dev disagrees: z2 +4.2, p 0.002, so it is a size-specific lead, section 8).
2. Most misses are not precision misses. Only 6 of 106 first-pass misses land within 5 px of the box and the median miss is 111 px away.
3. About 60 percent of misses are label errors. In a 60-miss audit by eye, 37 had the wrong box (62 percent), 11 were ambiguous, 12 were genuine model errors. On rows with a valid label the model scores about 95 percent (section 5).
4. Accessibility snapping (4 px, controls up to 160 x 64) can add at most +0.8 points here (oracle). It is on by default because it costs nothing and cannot move a click onto a different control (section 6).
5. One serving path per comparison. The same base model scores 0.708 in bf16 on the box (native resolution) and 0.788 on the host (section 3). The whole gap sits on images under 0.5 MP, which the host upscales to at least 1024 image tokens.

## 2. Data and method

- Test: first 500 rows of `guirilla_test.jsonl` (the rows of the box evals). Dev: 520 rows of the dev split (`dev520r.jsonl`, image paths relative). Both are macOS GUIrilla screenshots with one ground-truth box; a hit is a point inside the box in pixels. Rebuild: `rsync -a --files-from=<list> nightfoll-vast:/workspace/train/ginput/guirilla/ <dir>` (read only on the box).
- Host: `http://192.168.1.20:8081`, model `holo` (Holo-3.1-4B Q4_K_M, llama.cpp, one slot shared with other workstreams, temperature 0, thinking off, 48 max tokens). Prompt and output space as in training (`ml/train/nf_train/prompts.py`, [0, 1000]). Pass 1 image capped to 1,003,520 pixels, sides multiples of 32.
- Zoom: crop window of fraction f of each side (at least 256 px, clamped inside the image) centred on the first point, upscaled to about 1 MP, grounded again, point mapped back. Arms: z2 (f = 1/2), z4 (f = 1/4), c4 (p1, then z2, then f = 1/4 around the z2 point). Gated policies zoom only when the passes disagree or when pass 1 is unsure (mean probability of its digit tokens).
- Size buckets by box area as a share of the image: tiny under 0.1 percent, small 0.1 to 0.5, medium 0.5 to 2, large over 2. Test has 46, 240, 146, 68 rows. Dev has 198, 197, 104, 21.
- Statistics: paired per row. McNemar exact two-sided on the discordant rows, plus a normal-approximation 95 percent interval of the mean paired difference.
- Latency: `server` is llama.cpp prompt plus generation time per call; `wall` also includes image resize and JPEG encoding on the Mac, the network and queueing behind other workstreams. Policy latency adds the passes the policy uses.

## 3. Results on the test split (n = 500)

| Arm | Acc | Fixed / broken | Paired diff, 95% CI (points) | McNemar p | Calls | Server p50 / p95 (s) |
|---|---|---|---|---|---|---|
| p1, one pass (base) | 0.788 | 0 / 0 | 0 | 1 | 1.00 | 1.29 / 1.48 |
| z2 always | 0.782 | 13 / 16 | -0.6 (-2.7, +1.5) | 0.711 | 2.00 | 2.55 / 2.86 |
| z4 always | 0.744 | 12 / 34 | -4.4 (-7.0, -1.8) | 0.002 | 2.00 | 2.58 / 2.88 |
| cascade p1, z2, c4 | 0.746 | 14 / 35 | -4.2 (-6.9, -1.5) | 0.004 | 3.00 | |
| z2 if moved > 0.03 diag | 0.780 | 8 / 12 | -0.8 (-2.6, +1.0) | 0.503 | 2.00 | |
| z2 if p1 conf below q25 | 0.792 | 7 / 5 | +0.4 (-1.0, +1.8) | 0.774 | 1.25 | 1.35 / 2.69 |
| z2 if p1 conf below q50 | 0.792 | 10 / 8 | +0.4 (-1.3, +2.1) | 0.815 | 1.50 | 1.91 / 2.79 |
| median(p1, z2, z4) | 0.778 | 7 / 12 | -1.0 (-2.7, +0.7) | 0.359 | 3.00 | |
| p1 + oracle snap 4 px | 0.796 | 4 / 0 | +0.8 (0.0, +1.6) | 0.125 | 1.00 | 1.29 / 1.48 |
| p1 + oracle snap 8 px | 0.800 | 6 / 0 | +1.2 (+0.2, +2.2) | 0.031 | 1.00 | 1.29 / 1.48 |

By size bucket (base to arm accuracy, fixed / broken), test:

| Bucket (n) | p1 | z2 | z4 | z2 if conf below q25 |
|---|---|---|---|---|
| tiny (46) | 0.46 | 0.48 (4 / 3) | 0.50 (5 / 3) | 0.52 (3 / 0) |
| small (240) | 0.79 | 0.78 (5 / 8) | 0.74 (6 / 19) | 0.79 (2 / 2) |
| medium (146) | 0.88 | 0.87 (2 / 3) | 0.81 (0 / 10) | 0.88 (2 / 2) |
| large (68) | 0.81 | 0.81 (2 / 2) | 0.79 (1 / 2) | 0.79 (0 / 1) |

Reading: zoom helps tiny targets a little (+1 to +3 rows of 46) and breaks small and medium ones, where the crop removes the context the model uses to pick the right element. An oracle that picks the best of p1, z2, z4, c4 per row reaches 0.832, so the passes disagree in useful ways but nothing in the pass outputs tells which one to trust (pass-1 confidence is 0.39 on hits against 0.33 on misses).

### Serving path

The same base model scores 0.788 on the host and 0.708 in bf16 HF on the Vast box (native resolution, pixel cap 1,003,520, no upscaling); the v2 adapter scores 0.786 on the box. Row agreement of the two base runs is 87.6 percent. Split by image size (accuracy on the same rows):

| Image size | n | base on box (bf16) | base on host (Q4) | v2 on box |
|---|---|---|---|---|
| under 0.25 MP | 42 | 0.357 | 0.643 | 0.643 |
| 0.25 to 0.5 MP | 129 | 0.698 | 0.884 | 0.860 |
| 0.5 to 1.0 MP | 199 | 0.714 | 0.744 | 0.724 |
| over 1.0 MP | 130 | 0.823 | 0.808 | 0.854 |

Images over 1 MP are capped identically on both paths and agree within 1.5 points. Every image under 0.5 MP gains 19 to 29 points on the host, which resizes it up to at least 1024 image tokens (every host call used 1230 prompt tokens on average whatever the image size). So the gap is the upscaling, not quantisation, and fine-tuning on native-resolution inputs already taught v2 the same thing (its small-image scores equal the host base). Not tested directly because it needs bf16 with upscaling on a GPU box (no Vast this session). Consequence: this host already applies a zoom to small screenshots, which is why an explicit crop adds nothing; compare adapters and bases on one serving path only, and when the Q4 host serves the fine-tuned adapter, re-measure.

## 4. Dev split (n = 520)

Same arms on 520 dev rows (not used to choose anything before this table). Base accuracy 0.615, much lower than test (0.788) because dev has far more tiny targets (198 of 520 against 46 of 500) and more images the host does not upscale.

| Arm | Acc | Fixed / broken | Paired diff, 95% CI (points) | McNemar p | Calls |
|---|---|---|---|---|---|
| p1, one pass (base) | 0.615 | 0 / 0 | 0 | 1 | 1.00 |
| z2 always | 0.658 | 35 / 13 | +4.2 (+1.6, +6.8) | 0.002 | 2.00 |
| z4 always | 0.621 | 31 / 28 | +0.6 (-2.3, +3.5) | 0.795 | 2.00 |
| cascade p1, z2, c4 | 0.635 | 37 / 27 | +1.9 (-1.1, +4.9) | 0.260 | 3.00 |
| z2 if moved > 0.03 diag | 0.638 | 16 / 4 | +2.3 (+0.6, +4.0) | 0.012 | 2.00 |
| z2 if p1 conf below q25 | 0.644 | 16 / 1 | +2.9 (+1.3, +4.4) | 0.0003 | 1.25 |
| z2 if p1 conf below q50 | 0.652 | 24 / 5 | +3.7 (+1.6, +5.7) | 0.0005 | 1.50 |
| median(p1, z2, z4) | 0.658 | 25 / 3 | +4.2 (+2.3, +6.2) | under 0.0001 | 3.00 |
| p1 + oracle snap 4 px | 0.629 | 7 / 0 | +1.3 (+0.4, +2.3) | 0.016 | 1.00 |
| p1 + oracle snap 8 px | 0.646 | 16 / 0 | +3.1 (+1.6, +4.6) | under 0.0001 | 1.00 |

By size bucket (p1 to z2 accuracy), dev: tiny (198) 0.52 to 0.57, small (197) 0.65 to 0.69, medium (104) 0.68 to 0.74, large (21) 0.81 to 0.81. Server latency per extra call: p50 1.26 s, p95 1.48 s (z2), the same as test.

Reading: on dev, zoom 1/2 helps in every bucket (+4.2 points, p 0.002) and the confidence gates help too (+2.9 at 1.25 calls). On test the same arm is flat. The two splits disagree because dev is dominated by tiny targets and small images, where the extra view matters, while test is dominated by small and medium targets on images the host already upscales. Oracle snapping at 4 px adds +1.3 here (+0.8 on test).

## 5. Label audit

60 first-pass misses of the test split were drawn at random (seed 1, of 106), rendered with the label box (green), pass 1 (red cross) and zoom 1/2 (blue cross) by `render_miss.py`, and rated by eye. Verdicts per row are in `evals/grounding_zoom/audit_test.json`.

| Verdict | Rows | Share of the 60 |
|---|---|---|
| wrong label (box unrelated to the instruction, misaligned, or on empty space) | 37 | 62% |
| ambiguous (two or more defensible targets: duplicate buttons, field versus its icon, window close versus in-app close) | 11 | 18% |
| label valid, model wrong | 12 | 20% |

Typical wrong labels: the box on a different control than the one described (a close icon for "open the main application menu"), a box on blank space of a dialog, boxes shifted by a row, and instruction text that does not match the element name (`Show all earlier files` on a volume icon). In several wrong-label rows the model's click is plainly right (close button, Exchange tab, Pause button).

Estimates (one rater, 60 rows, so wide intervals; Wilson 95 percent for the wrong share is about 49 to 73 percent):
- Misses: 106 of 500 rows. About 65 of them (13 percent of all rows) have a wrong label, about 20 (4 percent) are ambiguous, about 21 (4 percent) are real model errors.
- Accuracy on rows with a valid, unambiguous label: 394 hits of about 415 rows, about 0.95.
- Reading the 0.788 as a lower bound on the model: the benchmark charges the model for label errors worth about 13 points (wrong labels) to 17 points (with ambiguous rows). Further training on this data mostly teaches the noise, which fits the saturation result. The next gains are in cleaning labels (drop rows whose label text and instruction disagree, require the box to contain visible content) and in a second label source (ScreenSpot-v2, GroundCUA), not in more epochs.

## 6. Accessibility snapping

Design (macOS `Snap.swift`, Windows `snap.rs`, same rule and result keys):
- The rule: an enabled control no larger than 160 x 64 whose frame is within 4 px of a coordinate click, centre as target. It is a near-miss fixer, not a target changer.
- Guards that keep that property: only actionable roles are candidates (button, check box, radio, pop-up, menu item, link, tab, slider, text field, split button; containers, lists and list rows are not); a point already inside a control stays (`centre_inside` centres it; off because centring can pick another segment of a composite control); two controls about equally near mean no snap (runner-up must be 1.6 times further).
- macOS: the element under the point comes from `AXUIElementCopyElementAtPosition`, its window is walked breadth first (bounded: 1500 nodes, depth 14, pruned by frame) for candidates near the point. Windows: UI Automation `ElementFromPoint` on the click and eight neighbours one radius away, each with three ancestors, so a label inside a button yields the button.
- Defaults 4 px (logical points on macOS, physical pixels on Windows), 160 x 64. Off switch: `executor.snap_px = 0` in the agent config or `NIGHTFOLL_SNAP_PX=0` (also `off`); a number up to 64 sets the radius; `NIGHTFOLL_SNAP_CENTRE_INSIDE=1` centres inside points. The agent passes the value to the executor process. Only `ui_click` by coordinates snaps; ref clicks, `ui_move` and `ui_drag` never do.
- Telemetry: each `ui_click` result carries `snap` (nearest, inside, ambiguous, tooFar, noCandidate) and, when the point moved, `snap_from_x`, `snap_from_y`, `snap_role`, `snap_moved`. The agent logs one `click snap` event per decision (target `nf_snap`: tool, reason, from, to, role) and keeps it on `ExecutedCall.snap`, so a user trial counts how often it fires and on which roles.

Value on the data. No dataset here carries an accessibility tree, so the bound uses the label box as the only candidate element (no distractors, perfect element list), box at most 160 x 64 (64.6 percent of test rows):

| Radius | p1 hits | gain | z2 gain |
|---|---|---|---|
| 4 px | 0.796 | +4 rows (+0.8 points, p 0.125) | -0.2 |
| 8 px | 0.800 | +6 rows (+1.2 points, p 0.031) | +1.0 |

Near-miss share of first-pass misses: within 5 px 6 of 106, within 10 px 12, within 20 px 17, within 40 px 29, within 80 px 45. The real gain is below the oracle and depends on how often a click falls on a screenshot of a Mac that exposes an accessibility tree; it cannot be measured offline. The user trial measures it through the snap telemetry above.

## 7. Agent path

`nf-grounder` (Holo client with config-flagged zoom, pure geometry tested against four real z2 rows from the host) is wired into the agent as `Agent::click_target(instruction)`: capture the screen (`screen_capture`, longest side 2048), ground with the configured zoom mode, convert the pixel with `origin_x`, `origin_y`, `screen_per_pixel`, then `ui_click` through the safety gate and the report. Mock-executor tests cover zoom off, zoom always and the failure paths. The planner does not call it yet: `spec/tools.json` has no vision-click tool, so the planner prompt and a `ui_click_target` tool are the next step (architecture step 7).

Cost of the flag, from the host timings: zoom adds one grounder call (server p50 1.3 s, wall 2 to 3 s on this shared host); the confidence-gated variant adds 25 to 50 percent of that.

## 8. Decision

Rule, fixed before the dev split was analysed: the default mode is the cheapest arm whose paired accuracy gain over one pass is positive with McNemar p below 0.05 on both test and dev, and whose added server p95 is under 1.5 s; otherwise zoom stays off.

Applying the rule: z2 always has a positive gain on dev (+4.2, p 0.002) but not on test (-0.6, p 0.71), so it fails the "positive with p below 0.05 on both" clause. The confidence-gated arm (z2 if p1 confidence below q25, 1.25 calls, +2.9 on dev with p 0.0003) is also flat on test (+0.4, p 0.77) and fails for the same reason. No arm passes on both splits.

**Chosen default: zoom off** (`zoom = "off"`, one grounder call). The code path stays in `nf-grounder` behind the config flag, and the evidence says when it is worth turning on: a screen full of tiny targets (under 0.1 percent of the screen) on a small image. For that case the pooled tiny-bucket rows (46 on test, 198 on dev) favour z2 by about +4 to +5 points, which is a lead for a later size-gated policy (zoom only when the pass-1 click is on a tiny element), not a result: it was chosen after seeing both splits and needs a fresh split to confirm. Snapping stays on by default (macOS and Windows, 4 px, off with `NIGHTFOLL_SNAP_PX=0` or `executor.snap_px=0`); the oracle gain is positive on both splits (+0.8 and +1.3).

## 9. Next

- Label cleaning is done for the test set (session 3): 260 rows audited (every miss of base and v2 on the box runs, plus 100 random hits), 52 wrong labels, 22 ambiguous. On the clean set (448 rows) base scores 0.781 and v2 0.871 (original 0.708 and 0.786). Card `docs/data/guirilla-test-clean-card.md`, data `evals/grounding_zoom/guirilla_test_clean.jsonl`, training-data filter proposal `docs/data/label-quality-filter.md`. Still open: draw corrected boxes for the 50 wrong rows from full screenshots, and run the filter on training rows.
- Serve the fine-tuned adapter on the host (merged GGUF) and rerun this study on that path, since the base and the adapter respond differently to the host's upscaling.
- Vision-click tool in the spec and planner, then the user trial for snap telemetry.
