# New-action training mix v1 (data card)

Status: built 2026-12-20 on the Mac, checked, not yet trained on. Builder `ml/data/mix/build_newaction_mix.py`, config `ml/data/mix/newaction_mix_v1.json`, checker `ml/data/mix/check_newaction_mix.py`.
Output `~/nightfoll-data/mixes/newaction_v1/` (`ground_{train,val,test}.jsonl`, `tasks_{train,val,test}.jsonl`, `files_<job>.txt`, `manifest.json` with every count, drop and sha256);
planner rows `~/nightfoll-data/datasets/planner_na/` (`nf_train.build_newaction_data`); training files `~/nightfoll-data/datasets/ground_na_v3_{A,B,C}/` (`build_na_ground_train.py`).
Nothing here is in git. Phase 1 source card: `docs/data/new-action-card.md`. How the rows are used at run time: `docs/design/pointer-grounding.md`.

## What is in it

The phase 1 rows (215,555) were cut down to what can teach WHERE (grounder) or WHEN (planner):

| Source | Phase 1 rows | Used | Why |
|---|---:|---|---|
| AgentNet macOS and Windows | 35,581 | drag, scroll at a point, a few moves (AgentNet moves only for the grounder) | real desktops, step text describes the target |
| DragOn | 80,386 | drag, capped (1,100 grounding rows) | rendered, box endpoints; capped so it cannot dominate |
| GUI-Drag | 60,921 | drag, capped (900 grounding rows) | text selection on pages; capped |
| T2T-v1 | 9,004 (4,316 rebuilt on the Mac) | drag, scroll, hover (1,400 grounding rows) | annotator-marked hovers; restricted research-only licence, tagged `restricted`, never published |
| WebChain | 2,418 | English "Hover X" moves and drag starts (290 rows) | the instruction names the element; drag end is not described, so start only |
| MolmoWeb | 5,607 | scroll only (250 rows, generated text "Scroll down the main content") | no description of the target in the source |
| GUIAct | 7,864 | none | instruction is the web task question, not the target |
| VideoCUA | 11,295 | none | instruction is the whole task, moves are cursor transits |
| GUI-Odyssey | 1,986 | none | Android swipes and long presses, reserved for the android workstream |
| ScreenDrag | 493 | none (eval and path-shape calibration only) | licence unstated |

T2T: the 9,004-row file exists only on the Vast box; 14 desktop and 7 web shards were re-converted on the Mac (11 GB streamed, shards deleted after use, 1.5 GB of frames kept in
`~/nightfoll-data/nat2t_mac`) giving 4,316 rows (2,072 scroll, 1,854 drag, 390 move), run through the same leak filter. Token read from the Keychain into one environment variable, never printed.

## Training rows (grounder), tier 1 is the fallback run, all is the main run

| | tier 1 | all |
|---|---:|---:|
| rows | 4,126 | 7,497 |
| ui_drag (start and end rows) | 2,750 | 4,790 |
| ui_scroll | 1,000 | 2,050 |
| ui_move | 376 | 657 |

By source (all): agentnet macOS 2,156, agentnet Windows 1,401, T2T 1,400 (desktop 764, web 636), DragOn 1,100, GUI-Drag 900, WebChain 290, MolmoWeb 250. Largest source share 28.8 percent,
drag 64 percent, scroll 27 percent, hover 9 percent. By platform: macOS 2,156 (29 percent), Windows 1,401, web (rendered pages and web) 3,176, desktop (OS not recorded) 764.
Tasks (one tool call each) in train: 5,147 (drag 2,440, scroll 2,050, hover 657); scroll tasks: AgentNet macOS 850, Windows 500, T2T 450, MolmoWeb 250.
Selection per (action, source, platform) is stratified over the source's domain and image width (round robin), at most 2 tasks per screenshot for DragOn and GUI-Drag, 3 for the rest, duplicate
(screenshot, start point) pairs removed. Resolutions follow the sources (1280x720 to 1920x1080 for AgentNet and T2T, 1536x864 DragOn).

Grounding row: `instruction` = role prefix + the instruction of the source (`Start point of the drag: `, `End point of the drag: `, `Scroll area: `, `Hover target: `), `bbox` = the DragOn box or a
tolerance box centred on the labelled point (drag max(8 px, 1 percent of the long side), hover max(10, 1.5 percent), scroll max(20, 8 percent)), so the training target (box centre) is the labelled
point, `point` is the exact label, `role`, `action`, `platform` (rendered pages without OS are tagged `web`, raw tag kept in `platform_raw`), `task_id`, `box_kind`, `tier`, `restricted`.
`image` is `<job>/<relative path>` like the v2 box subset.

## Held-out sets

Split by unit, never by row: screenshots within 2 bits of each other, trajectories and (small) AgentNet apps are one unit; a unit is wholly test, val or train. Large AgentNet apps (over 300 tasks, for
example the browser) are split by trajectory, which the checker reports as `apps_in_both_large_split_by_trajectory` (11).

| set | rows | drag | scroll | hover | use |
|---|---:|---:|---:|---:|---|
| val | 305 | 195 | 70 | 40 | selection and early stopping of the grounder run (150 rows per evaluation) |
| test | 735 | 470 | 170 | 95 | final report, never trained on, never used for selection (agentnet macOS 160, Windows 125, DragOn 140 from its official test split, T2T 140, GUI-Drag 100, WebChain 40, MolmoWeb 30) |

Planner (`planner_na`): train 3,899 rows (tier 1 is 2,599; the planner mix samples by weight, tiers are only for the grounder run), val 241, eval 604 (synthetic with held-out vocabulary and wording 300,
real instructions from held-out units 304). Train by category: drag 1,352, hover 631, scroll 455, scroll from real instructions 450, modifier clicks 345, hold clicks 216, controls 250, key holds 116, button clicks 84.

## Checks (all pass, `check_newaction_mix.py`)

- Leak: 6,890 eval hashes (ScreenSpot-v2, ScreenSpot-Pro, UI-Vision, AgentNetBench, OSWorld-G, GUIrilla test, dev slices); 551 tasks dropped at 6 bits (103 would have gone at the converters' 4 bits): DragOn 136,
  GUI-Drag 134, AgentNet Windows 170, macOS 48, T2T 29, MolmoWeb 33, WebChain 1. After the filter: 0 train images within 6 bits of an eval hash, 0 val or test images within 6 bits.
- Against the grounder v2 sets: 80 tasks within 4 bits of a v2 val row dropped; 2,473 tasks within 4 bits of a v2 train row are kept for training but never used for val or test (0 val or test rows near v2 train).
- 0 train images within 2 bits of a val or test image, 0 shared task ids, 0 shared image paths, 0 val and test overlaps, 0 boxes outside the image, 0 points outside their box.
- Planner: 0 eval or val utterances in train (casefolded), 1 row dropped for colliding with the sealed suite hashes.
- UI-Vision (600-row element grounding sample) and OSWorld-G (470 bbox rows) are converted by `ml/train/scripts/make_heldout_eval.py` into `~/nightfoll-data/evals/heldout`; they are in no training file, no val file and no supervisor.

## Known weaknesses

- Hover is thin and noisy: 657 rows, of which only T2T (250) is a hover someone meant, the AgentNet moves (207) prepare a click and WebChain (200) folds hover into click. Expect the weakest score here.
- Scroll amounts of AgentNet and T2T are wheel clicks and rounded; for the planner the amount of a real row is capped at 20 and softened by wording ("slightly"), the score ignores magnitude for them.
- AgentNet step text and drag descriptions were written by a closed model at the dataset authors (not by us). T2T is restricted research-only; train with it only as a switchable source (`--drop-na-source t2t`) so its effect can be measured and removed.
- DragOn and GUI-Drag endpoints are box centres and word edges, GUI-Drag has no OS tag; tolerance boxes mean "inside the box", not a pixel-exact label.
- No hold or modifier data from real screenshots exists; the planner rows for those are synthetic text, the grounder does not need them.
