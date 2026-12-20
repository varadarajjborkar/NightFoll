# Dataset card: new-action set, phase 1 (real data)

Status: phase 1 collected and counted, 215,555 rows in 10 sources (2026-12-19, final counts after GUI-Drag). Every rows file passed the 0.3.0 validator and the eval-leak filter. Rows per file are in the Counts section; the images stay in the Kaggle kernel outputs named by `image_job` (and on the Vast box for T2T). Phase 2 (synthetic hold, modifier click, path drag) is designed separately and is not part of this card. The training mix cut from these rows (caps, splits, leak results) is in `docs/data/new-action-mix.md`.

## What it is

Rows that teach the 0.3.0 pointer tools of `spec/tools.json`: `ui_drag` (from, to), `ui_scroll` at a point (`x`, `y`, `dx`, `dy`), `ui_move` (hover), and the small number of `ui_click` and `ui_key` rows that carry `modifiers` or `hold_ms` where a source logs them. One row is one tool call with the screenshot it was issued on, the source instruction, the licence and quality flags. Arguments are in the spec's screen space (`origin + pixel * screen_per_pixel`, stored per row so it stays valid after images are resized). Every row passed the same validator as the spec (argument names, enums, caps, x with y, both drag ends) and an eval-leak filter (perceptual hash within 4 bits of ScreenSpot-v2, ScreenSpot-Pro, UI-Vision, AgentNetBench or OSWorld-G images).

## Sources and licences

| Source | What it gives | Licence | Notes |
|---|---|---|---|
| AgentNet (xlangai/AgentNet) | drag, scroll at a point, lone moveTo on macOS and Windows | MIT | human demonstrations; step text written by a closed LLM at the authors |
| VideoCUA (ServiceNow/VideoCUA) | stand-alone moves, drags with real duration, press and hold, modifiers and key holds from key events | MIT | desktop apps, OS not recorded |
| DragOn (Hcompany/DragOn) | drag grounding on text highlight, sheet cells, slide resize, sliders | Apache-2.0 | rendered pages, capped subset (5,000 images per domain, up to 4 tasks each), public eval rows are split=test |
| GUI-Drag (osunlp/GUI-Drag-dataset) | text-selection drags, 60,921 rows on 12,000 images | Apache-2.0 on the Hub, GitHub states none | web pages and paper-style documents; endpoints are word edges (flag `word_edge_endpoints`); coordinates rescaled to the image size |
| MolmoWeb HumanSkills and HumanTrajs (allenai) | web scroll at a point, drags | ODC-BY 1.0 (HumanTrajs card has no licence field, treated like its sibling) | human collected |
| GUIAct web-multi (yiye2023/GUIAct) | web hover (point inside the element box) and select_text drags | Apache-2.0 on the Hub, CC BY 4.0 on GitHub | human web browsing, official test files are split=test |
| WebChain seed_sft (webagentlab/webchain) | web hover and drag | CC BY 4.0 | hover has no dwell, 40 percent of titles Chinese |
| ScreenDrag test split (h-siyuan/ScreenDrag) | drags with a recorded press-to-release path (the only source of `path`) | none stated, experimental=true | 493 episodes in 5 categories; 224 paths are straight lines; calibration of path shape only |
| GUI-Odyssey (OpenGVLab/GUI-Odyssey) | small mobile mix: long presses (hold imputed) and swipes with path, platform android | CC BY 4.0 | tagged `mobile_long_press` and `mobile_swipe`, a minority to down-weight or drop |
| T2T-v1 (PrentisAI/t2t-v1) | desktop and web drag, scroll at a point, move from tutorial videos | restricted research-only: no redistribution, delete within 30 days of notice | experimental, private, never in a public Kaggle dataset |

Not used or not licensed for use: Uni-GUI-OpenMobile (agent-generated mobile, 9.4 GB, small yield, skipped), ScaleCUA-Data (no licence tag; annotations counted only), GUI-360 and OmniACT (no verified target actions).

## Counts

**Rows per action**

| action | rows |
|---|---:|
| ui_drag | 173,367 |
| ui_scroll | 27,554 |
| ui_move | 14,023 |
| ui_click | 571 |
| ui_key | 40 |
| total | 215,555 |

**Rows per action and source**

| source | ui_drag | ui_scroll | ui_move | ui_click | ui_key | total |
|---|---:|---:|---:|---:|---:|---:|
| dragon | 80,386 | 0 | 0 | 0 | 0 | 80,386 |
| guidrag | 60,921 | 0 | 0 | 0 | 0 | 60,921 |
| agentnet | 16,172 | 19,136 | 273 | 0 | 0 | 35,581 |
| videocua | 1,133 | 0 | 10,042 | 80 | 40 | 11,295 |
| t2t | 3,785 | 4,400 | 819 | 0 | 0 | 9,004 |
| guiact | 6,452 | 0 | 1,412 | 0 | 0 | 7,864 |
| molmoweb | 1,589 | 4,018 | 0 | 0 | 0 | 5,607 |
| webchain | 941 | 0 | 1,477 | 0 | 0 | 2,418 |
| odyssey | 1,495 | 0 | 0 | 491 | 0 | 1,986 |
| screendrag | 493 | 0 | 0 | 0 | 0 | 493 |

**Rows per action and platform**

| platform | ui_drag | ui_scroll | ui_move | ui_click | ui_key | total |
|---|---:|---:|---:|---:|---:|---:|
| unknown | 141,800 | 0 | 0 | 0 | 0 | 141,800 |
| windows | 12,079 | 12,608 | 266 | 0 | 0 | 24,953 |
| web | 10,022 | 6,378 | 3,293 | 0 | 0 | 19,693 |
| desktop | 3,878 | 2,040 | 10,457 | 80 | 40 | 16,495 |
| macos | 4,093 | 6,528 | 7 | 0 | 0 | 10,628 |
| android | 1,495 | 0 | 0 | 491 | 0 | 1,986 |

**Rows per action, source and platform**

| action | source | platform | rows |
|---|---|---|---:|
| ui_click | odyssey | android | 491 |
| ui_click | videocua | desktop | 80 |
| ui_drag | dragon | unknown | 80,386 |
| ui_drag | guidrag | unknown | 60,921 |
| ui_drag | agentnet | windows | 12,079 |
| ui_drag | guiact | web | 6,452 |
| ui_drag | agentnet | macos | 4,093 |
| ui_drag | t2t | desktop | 2,745 |
| ui_drag | molmoweb | web | 1,589 |
| ui_drag | odyssey | android | 1,495 |
| ui_drag | videocua | desktop | 1,133 |
| ui_drag | t2t | web | 1,040 |
| ui_drag | webchain | web | 941 |
| ui_drag | screendrag | unknown | 493 |
| ui_key | videocua | desktop | 40 |
| ui_move | videocua | desktop | 10,042 |
| ui_move | webchain | web | 1,477 |
| ui_move | guiact | web | 1,412 |
| ui_move | t2t | desktop | 415 |
| ui_move | t2t | web | 404 |
| ui_move | agentnet | windows | 266 |
| ui_move | agentnet | macos | 7 |
| ui_scroll | agentnet | windows | 12,608 |
| ui_scroll | agentnet | macos | 6,528 |
| ui_scroll | molmoweb | web | 4,018 |
| ui_scroll | t2t | web | 2,360 |
| ui_scroll | t2t | desktop | 2,040 |

**Splits**

| split | rows |
|---|---:|
| train | 209,231 |
| val | 5,095 |
| test | 1,229 |

**Rows that carry a timing, path, modifier or button argument**

| action | argument | rows |
|---|---|---:|
| ui_click | button | 1 |
| ui_click | count | 1 |
| ui_click | hold_ms | 527 |
| ui_click | modifiers | 44 |
| ui_drag | button | 3 |
| ui_drag | duration_ms | 1,133 |
| ui_drag | modifiers | 5 |
| ui_drag | path | 1,987 |
| ui_key | hold_ms | 40 |
| ui_move | modifiers | 5 |
| ui_scroll | x_y | 23,154 |

**Licence per source**

| source | licence | status | rows |
|---|---|---|---:|
| agentnet | MIT | ok | 35,581 |
| dragon | Apache-2.0 | ok | 80,386 |
| guiact | Apache-2.0 | ok | 7,864 |
| guidrag | Apache-2.0 | ok | 60,921 |
| molmoweb | ODC-BY-1.0 | ok | 5,607 |
| odyssey | CC-BY-4.0 | ok | 1,986 |
| screendrag | unstated | experimental | 493 |
| t2t | T2T-v1 restricted research-only: no redistribution, delete within 30 days of notice | experimental | 9,004 |
| videocua | MIT | ok | 11,295 |
| webchain | CC-BY-4.0 | ok | 2,418 |

**Exact counts for the actions the training mix cares about** (all rows files, T2T from its counts file)

| question | rows | where |
|---|---:|---|
| ui_move | 14,023 | videocua 10,042, webchain 1,477, guiact 1,412, t2t 819, agentnet 273 |
| ui_drag in total | 173,367 | dragon 80,386, guidrag 60,921, agentnet 16,172, guiact 6,452, t2t 3,785, molmoweb 1,589, odyssey 1,495, videocua 1,133, webchain 941, screendrag 493 |
| ui_drag without path (start and end only) | 171,380 | every source except screendrag and odyssey; 1 odyssey row has an empty path |
| ui_drag with a non-empty path | 1,987 | screendrag 493 (desktop, no platform tag), odyssey 1,494 (android swipes) |
| ui_drag with duration_ms | 1,133 | videocua only (upper bound) |
| ui_drag with modifiers | 5 | videocua |
| ui_click with hold_ms | 527 | odyssey 491 (imputed 800 ms), videocua 36 |
| ui_click with modifiers | 44 | videocua |
| ui_click with hold_ms and modifiers | 0 | none |
| ui_scroll with x, y | 27,554 of 27,554 | agentnet 19,136, molmoweb 4,018, t2t 4,400 (T2T counted from its counts file, its converter always sets x, y) |
| ui_key with hold_ms | 40 | videocua |

## Known biases and gaps

- Real hold and modifier rows are tiny: VideoCUA logs 36 holds (clicks), 40 key holds and 49 rows with modifiers (44 clicks, 5 drags, 5 moves); the `hold_ms` rows from GUI-Odyssey (491) are long presses on Android with an imputed 800 ms (flag `hold_imputed`), so they carry the intent and no timing. There are 0 real modifier clicks outside VideoCUA. Hold, modifier click, multi-point `path` and drag `duration_ms` at scale are synthetic-only (phase 2). Models trained only on this set will almost never emit them.
- Drags have only a start and an end point in every source except two: `path` is empty everywhere but ScreenDrag (493 rows, licence unstated, experimental) and the GUI-Odyssey mobile swipes (about 1,500, android), so desktop path shape rests on ScreenDrag alone, and 224 of its paths are straight lines. AgentNet has no duration; VideoCUA durations include the time the human took to move, so they can be long (clamped to 10 s). Treat `duration_ms` from VideoCUA as an upper bound.
- DragOn (80,386) and GUI-Drag (60,921) are 82 percent of all drags and 66 percent of all rows. DragOn is rendered (box-centre endpoints, `synthetic_render`) and GUI-Drag is text selection on web and paper pages; weight or cap both when mixing, or the model will see mostly text highlights, sheet ranges, sliders and slide resizes. Real drags (AgentNet, VideoCUA, T2T, GUIAct, MolmoWeb, WebChain) are about 30K.
- Drag purpose is skewed to text selection, spreadsheet ranges, sliders and resize handles (DragOn and GUI-Drag are rendered or web pages, not native desktop windows). File drags, window moves, canvas strokes and reordering are rare.
- Hover is the thinnest action by real intent: VideoCUA has about 10K stand-alone move events (cursor moves between actions, not purposeful hovers, flag `no_hold_time`), AgentNet about 270 (7 on macOS), WebChain 1,477 (no dwell, its source folds hover into click), GUIAct 1,412 (no post-hover screenshot, `hover_unverified`; 778 more were dropped because the point was outside the recorded element), T2T 819 (annotators were told to mark visible hovers only). A move that was the aim of a click is deliberately not a hover row.
- Scroll amounts are mixed units: AgentNet and T2T count wheel clicks (spec lines, rounded; T2T fractions are rounded), MolmoWeb deltas are browser pixels with at least 50 kept (spec: 50 or more is pixels), so small pixel scrolls are missing.
- macOS is only AgentNet (about 4,100 drags and 6,500 scrolls). Windows is AgentNet. Linux, web and unknown-OS tutorial frames carry the rest; `platform` is `unknown` for rendered drag sets and `desktop` where the OS is not recorded.
- Closed-LLM text: AgentNet `instruction` and `thought` fields were written by a closed model at the dataset authors; the rest of the instructions are human or rule generated. No closed model was used by us.
- Coordinates in T2T and the rendered sets are image coordinates (`coord_space` = `image` or `viewport`), not true screen coordinates; the spec conversion needs the target screen's `screen_per_pixel` at training time if the model is trained on screen-space output, so keep `coord_space` as a feature or train on normalised coordinates.
- Splits are by trajectory, video, domain variant or image. DragOn eval and the GUIAct test files are the only split=test; use `split` and never re-split by row.
- Language: WebChain titles are about 40 percent Chinese; all other instructions are English. No Indian English, no dialects.

## What still needs synthetic data (phase 2 input)

| action or argument | real rows now | verdict |
|---|---:|---|
| `ui_click` with `hold_ms` | 36 desktop (VideoCUA), 491 Android with an imputed 800 ms | synthetic needed: desktop hold clicks with real timing, 500 to 2,000 ms |
| `ui_click` with `modifiers` (ctrl, shift, alt, cmd click) | 44 (VideoCUA only) | synthetic needed, the largest gap |
| `ui_click` with `modifiers` and `hold_ms`, `ui_drag` with modifiers | 0 and 5 | synthetic needed, small |
| `ui_key` with `hold_ms` | 40 (VideoCUA) | synthetic needed |
| `ui_drag` with `path` | 493 desktop (ScreenDrag, 224 straight) and 1,494 Android swipes | synthetic needed for curved and multi-point desktop paths |
| `ui_drag` with `duration_ms` | 1,133 (VideoCUA, upper bound) | synthetic or noisy real; AgentNet and T2T carry none |
| `ui_move` as an intended hover | about 3,700 intended (WebChain 1,477 and GUIAct 1,412 web, T2T 819 annotator marked) | fine for web, thin for desktop (T2T 415, AgentNet 273 of which 7 on macOS); VideoCUA's 10,042 are cursor transits |
| `ui_scroll` at x, y | 27,554 | enough; small pixel scrolls (under 50 px) are missing |
| `ui_drag` start and end | 171,380 | enough, but mostly text selection, sheets, sliders and resize handles |

## Known converter defect in the older AgentNet shards

The first AgentNet trajectory converter (nfdata-agentnet0 to 3, before the 2026-12-19 fix in `ml/data/convert/actions.py`) emitted a stray `ui_move` after every `moveTo` plus `scroll` pair and scroll without its x, y: 19,436 `ui_move` steps in those shards, about 19,000 false. The rows in this card come from the fixed converter (`agentnet_na.py`, 273 real moves). ml-train must drop `ui_move` steps from `agentnet.jsonl` in those shards or use these rows. The shards are 39.5 GB with 333,739 images, so regenerating them was judged not worth a CPU kernel run (a filter on `ui_move` steps is a one-liner for the trainer). Also drop the 86 screenshots listed in `agentnet_leaking_images.txt` (65 AgentNetBench, 16 UI-Vision, 4 ScreenSpot-v2, 1 ScreenSpot-Pro).
