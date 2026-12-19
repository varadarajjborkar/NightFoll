# Grounder mix v2 (manifest, session 8, 2026-12-20)

Builder: `ml/data/mix/build_ground_mix.py` with config `ml/data/mix/ground_mix_v2.json`. No data is in git. Output (Mac, rebuilt in 20 s from the kernel outputs):
`~/nightfoll-data/mixes/ground_v2/{train.jsonl, val.jsonl, experimental_gx_molmopoint.jsonl, manifest.json}`.
Rows are the unified grounding row (image path relative to the kernel output folder named by `image_job`, bbox in stored pixels) plus `mix_source`, `size_bucket`,
`screenshot_group`, `lf_flags`, `lf_drop_if_miss`, `label_score`. The manifest holds the config, every drop count, the distributions and the sha256 of the files.
Rebuild: `python3 -I ml/data/mix/build_ground_mix.py --config ml/data/mix/ground_mix_v2.json --out ~/nightfoll-data/mixes/ground_v2 [--total N] [--seed S]`.

Source files it reads (from `~/nightfoll-data/kaggle/nfdata_<job>/<job>/`): osatlas_macos, screen2ax_task (kernel guiset), uground_8k (guirilla), guirilla_train (guirilla-train),
gx_groundcua, gx_intentloc, gx_osatlas_windows, gx_osatlas_linux, gx_agentnet0..3_click, gx_showui. The old 3,600 GroundCUA rows (Vast box, element text as the instruction) are replaced by gx_groundcua
(same dataset, functional and descriptive instructions); the Vast box was not touched. MolmoPoint is filtered the same way but written to its own file and never enters train or val (decision pending with the user).

## Filters, in order

1. Label quality (simple, per source flags in the config). Box sanity: inside the image, both sides at least 3 px, area at most 35 percent of the screen (whole-window), aspect at most 40, area at least 0.002 percent
   (click-point sources store points as 12 px boxes and skip the area rules). Instruction sanity: at most 400 characters, at least 2 letters (1 for CJK, private-use icon glyphs and bare numbers do not count).
   Text agreement (only the OS-Atlas sources, whose instruction is the element name): the instruction must share a stem with the element text or role, contain a control word, or equal the text.
   GroundCUA only: rows phrased about the mouse ("move your mouse to ...", 3,545 of 15,436) are dropped, the pool stays large enough. Task-style sources (GUIrilla train, Screen2AX task) are not text-checked: their element text is a visual description, so a mismatch does not mean a wrong box.
2. Grounding-zoom filter (`evals/grounding_zoom/label_filter.py`, merged bac6156) is used as the coordinator recommended: rows are flagged, not dropped. We have no grounder predictions on these rows, so every row has `label_score: "unscored"`, `lf_flags` (size, aspect, mismatch, verb, role) and `lf_drop_if_miss` (the filter's own drop rule). ml-train drops a row when `lf_drop_if_miss` is true AND the final adapter misses it, and down-weights flagged rows the model hits.
3. Strict leak filter: phash within 6 bits (the converters used 4) of any hash of ScreenSpot-v2, ScreenSpot-Pro, UI-Vision, AgentNetBench, OSWorld-G, GUIrilla test (full and the clean 448-row set), the 520-row dev slice and the 300-row in-domain eval (6,890 unique hashes from ~/nightfoll-data/eval_hashes_ext.jsonl, eval_hashes.jsonl, guirilla_test_hashes.jsonl, eval_hashes_zoom.jsonl).
4. Screenshot groups (phash within 2 bits, across sources) keep one screenshot out of both train and val. Check: 0 groups and 0 images shared between train and val.

## Composition (train 39,995 rows, 28,302 screenshots; val 1,208 rows, 658 screenshots)

Weights are normalised over all sources. Per source: rows taken (a source with a smaller pool gives its shortfall to the others; at most 4 rows per screenshot, 10 for the two small macOS sets, 15 for ShowUI):

| Source | Platform | Weight | Rows in train | tiny / small / medium / large / point (%) | under 32 px at 1080p (non-point) | Licence tag |
|---|---|---|---|---|---|---|
| gx_groundcua | desktop | 16 | 6,334 | 47.0 / 42.2 / 0.2 / 0 / 10.7 | 12.1 % | MIT |
| gx_agentnet_macos | macOS (real) | 14 | 5,541 | point 100 | n/a | MIT |
| gx_osatlas_windows | Windows | 10 | 3,957 | 35.7 / 48.2 / 14.7 / 1.4 / 0 | 11.9 % | Apache-2.0 |
| gx_screenref_desktop | desktop (YouTube frames, 1920 to 4K) | 10 | 3,957 | point 100 | n/a | research-only |
| gx_intentloc | desktop | 9 | 3,561 | 24.9 / 50.8 / 20.7 / 3.5 / 0 | 5.0 % | research-only (IntentLoc) |
| osatlas_macos | macOS | 12 | 3,260 | 6.7 / 76.7 / 13.9 / 2.7 / 0 | 0.2 % | Apache-2.0 |
| screen2ax_task | macOS | 7 | 2,707 | 40.5 / 48.0 / 10.7 / 0.7 / 0 | 15.7 % | CC-BY-NC-4.0 |
| gx_agentnet_windows | Windows (real) | 6 | 2,374 | point 100 | n/a | MIT |
| gx_uground_web | web | 5 | 1,977 | point 100 | n/a | CC-BY-NC-SA-4.0 |
| guirilla_train | macOS | 5 | 1,977 | 21.2 / 44.5 / 24.2 / 10.2 / 0 | 4.6 % | CC-BY-NC-4.0 |
| gx_osatlas_linux | Linux | 4 | 1,582 | 39.2 / 55.4 / 4.2 / 1.1 / 0 | 15.1 % | Apache-2.0 |
| uground_8k | web | 4 | 1,582 | point 100 | n/a | derived from CC-BY-NC-SA |
| gx_showui | macOS, Windows, Linux | 3 | 1,186 | 32.6 / 46.1 / 17.2 / 4.0 / 0 | 10.3 % | none stated, experimental |

Inside a source, each size bucket gets a share proportional to the square root of its pool count (halfway between the natural mix and an even mix). `--no-research-only` leaves out the research-only rows (ScreenRef; 3,957 train rows) for anything that is published; IntentLoc carries its own research-only tag in the license field.
Platform of the train rows: macOS 14,445 (36 %), desktop-unknown 13,852 (35 %), Windows 6,467 (16 %), web 3,559 (9 %), Linux 1,672 (4 %). Real macOS and Windows click steps are 7,915 rows (20 %).
Size, all train rows: tiny 20.0, small 31.2, medium 7.1, large 1.4, point 40.3 percent; targets under 32 px at 1080p: 9.3 percent of the non-point rows.
Val: tiny 19.0, small 38.7, medium 3.7, large 0.8, point 37.7 percent; macOS 446, desktop 399, Windows 199, web 102, Linux 62; every source has at least 25 rows.
The point rows (AgentNet, UGround, ScreenRef, some GroundCUA) are human or dataset click points with no box: they train the click position but say nothing about target size, so size statistics exclude them.

## Resolution

Every row has `megapixels` and `downscaled_hint` (stored long side at least 1536, so the original was probably larger). Share of train rows above 2 megapixels as stored: 10.2 percent (val 9.1), almost all from ScreenRef (98.5 percent of its rows are stored at 1920 to 2560 long side, up to 3.7 MP; sources came as 1920x1080, 2560x1440 and 3840x2160 YouTube frames), plus Screen2AX 5.4 and GUIrilla train 1.5. All other sources are stored at 1536 long side or less (1.33 MP at 16:9), 42 percent of the rows were downscaled to 1536. ml-train can train the above-2-MP rows at a higher image-size limit by filtering on `megapixels > 2`.

## Findings

- The 520-row dev slice and the 300-row in-domain eval were cut from the same pools as the old mix (exact phash matches: 183 and 205 of the 1,137 distinct OS-Atlas macOS screenshots), so the strict leak filter removes 8,816 of 18,161 OS-Atlas macOS rows (about 48 percent; 8,553 of them already at 4 bits) and 1,167 of 5,874 Screen2AX rows. The old converter output only checked ScreenSpot-v2. This is why OS-Atlas macOS contributes 3,238 rows here instead of its 8,400 weight in the old mix.
- Going from 4 to 6 bits adds only 0.3 to 1.5 percent of a source's rows to the drops (osatlas_macos 8,553 to 8,816, GUIrilla train 1,085 to 1,421), so the phash neighbourhood is stable.
- The zoom filter flags 45 percent of Screen2AX task rows and 17 percent of GUIrilla train rows (their element text is a visual description of a functional instruction), but under 1 percent of the grounding-v2 sources. Its flags there are a model-miss screen, not a label verdict.
- ScreenRef and UGround were added in session 8 (details in docs/data/grounding-sources.md): ScreenRef rows are tagged research-only and stay on the laptop (images in ~/nf/gx/out/screenref/images, not uploaded anywhere); UGround rows and images are on the Mac under ~/nightfoll-data/gated/.
- AgentNet hand check (44 of 48 sampled macOS rows fetched, the Kaggle API answered 429 for the last four): 5 wrong, about 11 percent. AgentNet macOS platform labels are right (Windows words in 23 of 15,000 macOS step texts are generic "file explorer" mentions); the app name "file explorer" on macOS means Finder.
