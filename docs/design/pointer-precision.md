# Pointer precision: what may become a click, and a synthetic macOS pointing set

Status: sections 1 to 4 are implemented in the agent (branch `ws/pointer-precision`); sections 5 to 7 are the plan for the dataset and calibration. Progress and audit numbers:
the project notes. Builds on `docs/design/pointer-grounding.md` (the `screen:` ref contract) and the project notes.

Goal: about 95 percent of the clicks the agent makes are right, with very few false clicks. A wrong click is worse than a question, so the target is precision among the clicks made
(selective accuracy), with questions as the price. Not "95 percent of requests answered".

## 1. What the demo logs showed

The audit (`evals/pointing/audit_logs.py`, table in the progress file) classifies every pointer action of the ten demo logs of 2026-12-20 by where its coordinates came from.

- No planner raw `x`,`y` click appears in those logs. The coordinate clicks that were reported as planner guesses ("click on command centre" at 1168,328, "click on WhatsApp" at 433,854)
  are `route: screen target` blocks: the screen route sent the whole spoken sentence ("Uh could you please click on uh command centre?") to the grounder (`vision_click`), got a
  point, and clicked it with no check. Their blocks carry a `grounder` timing of about 2.3 s. The planner can still write raw numbers (nothing in the prompt or the schema forbids it),
  so section 2 closes that door as well.
- Two other defects were in the logs: `pointer ui_click ... via grounder "screen:#1"` and `"screen:ok"` (the planner wrote a placeholder where a description belongs and the resolver
  forwarded it to the grounder), and clicks on targets that live outside the attended window (the Control Center icon in the menu bar for "command centre") that no accessibility match
  or grounder pass can confirm.
- The grounder returns a bare point with no confidence, and most open grounders never refuse (VenusBench-GD refusal subset: Holo1.5-7B 0.00; research notes
  `pointing_gui_knowledge.md` section 1), so abstention has to be built around the model.

## 2. Policy in the agent

One module owns coordinates: `agent/crates/nightfoll-agent/src/agent/pointer.rs` for the decisions and `agent/crates/nf-screen/src/aim.rs` for the pure checks. The executor still
accepts numbers (`spec/tools.json` is shared with the planner training), but nothing the planner writes reaches it as a guess.

Planner calls (`ui_click`, `ui_move`, `ui_scroll`, `ui_drag`) with raw `x`,`y` go through `vet_planner_points` in `Agent::plan`, before the safety gate:

| situation | result |
|---|---|
| the request itself contains both numbers ("click at 433 854") | kept as written |
| the point lies in an element the planner was shown in its `[screen]` block and the label fits the request (at least half of the topic words) | the call uses that element's ref (the executor clicks its centre) |
| anything else, and the request names a target | `screen:<target>` where the target is the request with openers, verb and closers removed (`describe`) |
| scroll with no named area ("scroll down") | the point is dropped; the executor scrolls the window in front |
| anything else with nothing named ("click it") | the agent asks "Which one do you mean?" and calls nothing |

`screen:` refs then go through `resolve_screen_refs`: a placeholder description (`#1`, `ok`, `it`, `the second one`) is replaced by the target of the request or becomes a question; AX
first (exact, fuzzy and sound-alike layers of `nf-screen::match_target`), then the grounder. The screen route's `vision_click` now sends the cleaned target ("command centre"), not the
spoken sentence.

### Checking a grounder point (`Agent::locate`)

1. The attended window must be on the captured display (`screen_capture` always captures the main display); otherwise ask.
2. One grounder pass (about 2.3 s on the laptop).
3. An accessibility element under the point whose label fits the target confirms it at no model cost; the click moves to that element's centre (not for drag ends, where the point
   is the knob or the text edge).
4. Otherwise a second pass on a crop around the first point (the zoom window of `[grounder.zoom]`, `Grounder::verify_encoded`). The point is clicked only if the passes are within
   `[pointer] agree` (default 3 percent of the image diagonal). Disagreement is a question: "I am not sure which one is X. Can you tell me more, or where it is?" The first-pass point is
   kept; zoom is a check, not a refinement (the zoom study found no reliable accuracy gain, only disagreement as a signal).

This is the "disagreement-triggered" shape from the research notes: the extra pass runs only when the cheap evidence (AX) does not settle it. Added latency: one grounder call (the same
cost as the first pass, about 2 s on the RTX 4060 host) on clicks AX cannot confirm; none when it can. Recorded per click as `verify_ms` in the report and the debug record.

Not done, on purpose: N-sample dispersion (SafeGround style). It needs a calibration set to pick a threshold with a bound on the false-click rate; the debug records of section 3 are
that set. Until it exists the agreement threshold is a stated default, not a calibrated one. Likewise a "not found" class in the grounder itself waits for training (section 5).

Retina and displays: `screen_per_pixel` is points per image pixel (capture scale is capped at 1.0, so a 2x Retina display is captured in points, never backing pixels). The mapping now
uses the region and image sizes per axis (the executor rounds the image size) and falls back to `screen_per_pixel`. `screen_capture` with `target: "screen"` is always the main display. When the attended window is on another display, the agent now captures the front window instead
(`target: "window"`, whose region carries the display's origin, so the point mapping stays right: `Agent::shot_for_window`, e2e test
`a_window_on_another_display_is_captured_as_a_window_and_clicked`) and grounds inside it; if that capture still does not hold the window it asks as before. What stays
open is a point outside any window on a secondary display (its menu bar or desktop): that needs a `display` argument on `screen_capture` (spec change, not done).

### 2a. Confidence floor and calibration (live host)

A grounder point that no accessibility element confirms is clicked only when two things hold: the first pass was confident (`[pointer] min_conf`, the mean probability of the digit tokens
of the point, from the server's log probabilities; servers that send none skip the check) and the second pass lands within `[pointer] agree` of it. Either failing is a question.

Calibration (2026-12-21): `evals/pointing/live_calibrate.py` ran the first pass and the half-size zoom pass of the study against the served laptop host (Holo, Q4) on the 426 clean
GUIrilla test rows (wrong and ambiguous labels removed; 852 calls). That host is far more confident than the study passes: median 0.71 against 0.38, so the first default
(0.35, taken from the study) did nothing live. `offline_agree.py --target P` splits the rows in two halves by a hash of the id, picks `(min_conf, agree)` on one half and scores it
on the other (both directions).

| rule (426 clean rows) | clicks | precision | false-click rate | ask rate |
|---|---|---|---|---|
| first pass alone | 426 | 0.906 | 0.094 | 0.00 |
| agree 0.03 only | 394 | 0.921 | 0.073 | 0.075 |
| conf >= 0.60 only | 341 | 0.944 | 0.045 | 0.20 |
| conf >= 0.70 only | 190 | 0.984 | 0.007 | 0.55 |
| agree 0.05 and conf >= 0.60 | 331 | 0.949 | 0.040 | 0.22 |
| agree 0.05 and conf >= 0.62 (chosen) | 303 | 0.964 | 0.026 | 0.29 |

Split-half selection (held-out half, pick on the other):

| fit target | min_conf, agree picked | held-out precision | held-out false-click | held-out ask |
|---|---|---|---|---|
| 0.95 (half 0 fit) | 0.59, 0.05 | 0.949 | 0.039 | 0.24 |
| 0.95 (half 1 fit) | 0.61, 0.08 | 0.941 | 0.046 | 0.22 |
| 0.97 (half 0 fit) | 0.68, 0.25 | 0.991 | 0.004 | 0.50 |
| 0.97 (half 1 fit) | 0.62, 0.08 | 0.952 | 0.036 | 0.26 |

The default is `min_conf = 0.62`, `agree = 0.05`: the two 0.95 targets pick 0.59 to 0.61 and land at 0.94 to 0.95 on the held-out half, so 0.62 adds a small margin (per half, the
chosen rule gives precision 0.951 and 0.975, ask 0.27 and 0.30). Reading: on clean labels about 95 to 96 percent of the clicks that no element confirmed are right, with
false clicks at about 3 percent of requests, paid for by asking on roughly 29 percent of the unconfirmed ones. Clicks an accessibility element confirms (not measured here; element refs were 19 of 67
pointer actions in the demo logs) skip both checks and should be more precise than this. Caveats: clean labels only (on the raw dev split precision stays near 0.7 to 0.8, so 95 percent is a
number for clean targets); the threshold is tied to the served model and quantisation and must be recalibrated when it changes (`live_calibrate.py` then `offline_agree.py`); the
choice was made on the same 426 rows the table reports, only the split-half rows are held out. A consistent wrong answer (both passes and a confident model) is still clicked.

### 2b. Self-resolution before a question

A question that the screen, the conversation or the model can answer is a defect: the user asked once already. Since this section, a point that fails the checks of 2a (low
confidence, passes that disagree, no point at all) is no longer a question. It goes through a mandatory cascade, cheapest step first, and only a step whose own evidence is
unique and confident resolves it; otherwise the next step runs, and the last step is a question that names what was found.

Where it is enforced: `Agent::locate` is the only door to the grounder (`vision_click` for the screen route, `click_target`, the skills route and the perception route, and
`resolve_screen_refs` for planner `screen:` refs and for planner coordinates, which `vet_planner_points` turns into refs). `locate` calls `Agent::rescue` on every miss except the
one that no evidence can answer (the window is on another display). A source test (`no_route_reaches_the_grounder_except_through_locate`) fails if any other file calls the
grounder, and `tests/pointer_cascade_e2e.rs` drives the planner ref, screen target and guessed-coordinate routes through it with the mock executor. `[pointer] cascade = false`
restores the old behaviour (ask at once).

| step | evidence | resolves when | click point |
|---|---|---|---|
| `ax` | the elements of the attended window: label, role words, sound-alikes (`label_fit` at least 60) | exactly one enabled element fits (or exactly one has the exact label) and a grounder point lies within 12 percent of the region diagonal of it | element centre |
| `text` | static text of the window that carries the description | exactly one text fits, a clickable element holds it, a grounder point is near it | the holder's centre |
| `context` | `nf_context` entities store: person, last clicked element, app, the list in view (`Store::names`), plus the front app and window title | two or more elements fit and the names of the conversation match exactly one | element centre |
| `eliminate` | the same candidates, minus disabled, off the capture, covered by a sheet, menu, dialog or popover that does not contain them | exactly one is left | element centre |
| `vote` | zoomed crops (`[pointer] vote_scales`, 0.5, 0.33, 0.22 of each side) around the first-pass point, and around the second-pass point when there is one; the passes themselves count | at least `vote_min` (3) passes within `agree` of each other and more than half of all, and an enabled element that fits holds the voted point (`cascade::by_vote`) | element centre |
| ask | what was found | always last | none |

Order differs from the first sketch only in that elimination runs before the vote (it costs no model call). Each resolved point logs its step: `rep.pointer[..].check` is
`cascade:ax`, `cascade:text`, `cascade:context`, `cascade:eliminate` or `cascade:vote`, the debug record has a `cascade` field (`ask` when nothing resolved), and `nf_pointer`
logs `step`.

Risky requests (`nf_screen::is_risky`: send, delete, pay and the rest) are still asked even when the cascade resolved the target: the question names what was found ("For "the Send
button" I found the "Send" button at the bottom right. This one cannot be undone, so tell me yes by naming it."). A point the original rule accepted is clicked as before.

The question that remains is specific, never an open "where?": it names up to three candidates (the elements that fit, then the nearest element to each point the grounder gave, else
"the spot I found at the top left"), each with its role and where it is in nine cells of the capture, and says "do you mean A or B?". The choices are kept in the entity store
(`set_list`), so "the second one" answers it.

Measured offline (`evals/pointing/cascade_eval.py`, 426 clean GUIrilla test rows, the live passes of 2a, GUIrilla accessibility trees; the cascade is the product's own code,
run through `cargo run --example cascade_eval`; the vote uses 123 rows x 2 to 5 extra live passes against the laptop host, `vote_calibrate.py`). The baseline is the live rule:
clicked when confidence at least 0.62 and the passes agree within 0.05, or when an element under the first point fits the description.

| description | rule | clicks | precision | false-click rate | ask rate |
|---|---|---|---|---|---|
| task (the GUIrilla goal, "Upload a video file") | confident and agreeing only | 303 | 0.964 | 0.026 | 0.289 |
| | plus an element under the point (what 2a shipped) | 322 | 0.950 | 0.038 | 0.244 |
| | plus the cascade | 322 | 0.950 | 0.038 | 0.244 |
| name ("click on" the element's own name, 202 rows) | confident and agreeing only | 167 | 0.982 | 0.015 | 0.173 |
| | plus an element under the point | 192 | 0.979 | 0.020 | 0.050 |
| | plus the cascade | 194 | 0.979 | 0.020 | 0.040 |

Reading, without softening it:
- On goal-style instructions the cascade resolves nothing at the safe settings, because the instruction rarely contains the label (the tree has "OK", the user said "dismiss the error
  message"). Of the 104 rows still asked, 67 (65 percent) have the right element among the choices the new question names.
- On requests that name the thing, as voice requests do ("click on WhatsApp", "the Save button"), the asked share goes from 0.173 to 0.040 and false clicks stay at 0.020. Most of that
  drop (0.173 to 0.050) is the AX confirmation that 2a already had; the cascade adds the unique-label step (2 of 10 asked rows, both right). The 8 left are labels the matcher treats as no
  topic ("Where:", "Button", "...").
- The vote does not resolve on its own. Where the grounder was unsure, crops that agree with each other are right 79 percent of the time (89 of 123 asked rows agree, 70 right; with
  the crops' own confidence at least 0.5, 85 percent), so voting alone would raise false clicks from 0.038 to 0.085. It resolves only with an element that fits holding the point; on
  goal-style instructions no element fits at 60, so it stays silent (with a fit of 40 it resolved 13 of the 104 at 0.92 and added one false click). The vote needs the description to
  be a name; that is the case it is kept for.
- Steps 3 and 4 (context, elimination) have no ground truth in GUIrilla (one screenshot, no conversation); they are proven by unit tests (two people with the same first name, a
  disabled twin, a twin under a sheet) and by the e2e tests, not by a rate.
- Not measured: how often live requests name the thing and how many of the 29 percent asks of 2a fall in each class; the demo records (`[pointer] record`) are the set for that. False
  clicks of the 2a baseline on goal-style rows (0.038) come from the element-under-the-point confirmation, which moves a click to an element whose label fits an instruction;
  tightening it is a separate change.

Cost: steps 1 to 4 are pure and take microseconds. The vote costs `len(vote_scales)` grounder passes around the first point (the half-size one is the second pass when that ran) and the
same around the second point: 3 extra calls (about 6 s on the laptop host) after a low-confidence point, 5 after disagreeing passes. It runs only after steps 1 to 4 fell through, and
only for a point that lies inside the capture. Set `vote = false` to drop it.

### 2c. Time of the second pass and the vote (2026-12-21)

The 2026-12-21 15:01 demo showed a first pass of 4.3 to 4.6 s and a "second" grounder stage of 12 s twice. Where the time goes, measured against the served host with `evals/pointing/live_calibrate.py`'s
request: a grounder call costs about 3.7 to 4.4 s when the image is new and 1.4 to 1.5 s when the identical image and prompt repeat (the server reuses its prompt cache), and it does not depend on the pixel
count (0.25 MP, 0.4 MP, native 0.3 MP and 1 MP all within 3.6 to 4.5 s). So smaller crops buy nothing; the only lever is the number of calls. The host is `-np 1`: requests run one at a time, so asking
the passes in parallel buys nothing either. The 12 s stage is the cascade vote: three crops, one after the other, about 4 s each.

Two cuts, both decision-preserving on the calibration data:

1. `[pointer] skip_verify_conf` (default 0.70, 0 turns it off): a first pass at least that confident, with no accessibility element confirming it, is clicked without the second pass. On the 426 clean
   rows (`live_test_clean.jsonl`; the same rows and caveat as 2a: the threshold was not chosen on a held-out set, but the second pass has nothing to veto there): 190 rows have confidence 0.70 or more, 3 of
   them are wrong, and the second pass vetoed one point, a right one. Check `check="conf"` in the report.

   | skip the second pass at confidence | clicks | precision | false-click | ask | grounder calls per request |
   |---|---|---|---|---|---|
   | never (before) | 303 | 0.964 | 0.026 | 0.289 | 1.73 |
   | 0.75 | 303 | 0.964 | 0.026 | 0.289 | 1.51 |
   | 0.70 (chosen) | 304 | 0.964 | 0.026 | 0.286 | 1.28 |
   | 0.66 | 308 | 0.964 | 0.026 | 0.277 | 1.13 |
   | 0.62 (no second pass at all) | 310 | 0.965 | 0.026 | 0.272 | 1.00 |

   The last row says the second pass adds nothing over the confidence floor on this host and data; 0.70 is the cautious setting (a held-out recheck, or the demo records, should decide whether to go to
   0.62). Calls per request count a point under `min_conf` as one call (it is refused before the second pass).
2. The vote stops asking once its outcome is fixed (`vote_decided` in `agent/pointer.rs`, `Grounder::vote_encoded_until`): when the best group of agreeing points cannot reach `vote_min` and a majority
   even if every pass left joined it, or already holds both. After a low-confidence first pass the vote has the first point and three crops, three of four must agree: two crops that agree with the first
   fix it, two that both disagree make it impossible, so the third crop (4 s) is not asked in either case. The decision is identical to asking all passes (unit test over every agree/disagree pattern),
   so accuracy cannot change; the stage goes from about 12 s to about 8 s, and after disagreeing passes (up to five crops) it asks fewer in the same way.

Not done: a smaller pixel budget for crops (no gain, see above); a time cap on the vote (it would change decisions); running the grounder on the Mac (not in scope).

### Prompt

The system prompt line "take an element ref from ui_tree when there is one, else screen coordinates" invites guesses. It is left unchanged by default because the planner was
fine-tuned on that text (change it in training and serving together, as `pointer-grounding.md` section 3 says). The agent-side guard makes the old text safe. A future prompt version
should read: "Pointer tools take an element ref from ui_tree, or ref `screen:` plus a short description of the target. Never write x or y unless the user said the numbers." Removing `x` and
`y` from the planner's tool schema (grammar-constrained decoding) is the strict form and belongs with the next planner training run.

## 3. Debug records and replay

`[pointer] record = true` writes one folder per grounded click to `~/nightfoll-data/pointing/<unix time>-<trace>/` (never in git): `screen.jpg` (longest side `record_max_side`,
default 960), and `record.json` with the request, the target text, tool and role, the image and region sizes, the first point (image pixels and screen units), the second pass point and
distance, the AX candidates with fit scores, the element that confirmed it, the chosen point, the decision (`click`, `ask`, `failed`), the reason and the timings. Off by default
(cost: a JPEG per click, a few tens of KB); the demo launcher can set it with `NIGHTFOLL_...` config. It contains screen content, which is why it stays out of git and reports.

To turn demos into a labelled set, add to `record.json` either `"truth": [x, y]` or `[x, y, w, h]` (screen units) or `"should_ask": true`. `evals/pointing/replay.py` re-applies the
decision rule to the records and prints precision, recall, false-click rate and ask rate, and with `--sweep` the same over thresholds of `agree`. That sweep is how the default
threshold gets calibrated from real demos instead of guessed.

## 4. Metrics

For a labelled record set: precision = right clicks / clicks made; recall = right clicks / answerable records; false-click rate = wrong clicks (including clicks where a question was
right) / all records; ask rate. The target is precision at or above 0.95 with the ask rate as low as that allows. A threshold is accepted only from the sweep on a held-out part of the
records, never on the records it was tuned on.

## 5. Synthetic macOS pointing set (plan, no GPU job started)

Why: the grounder (Holo-3.1-4B, LoRA v2) was tuned on a macOS-heavy mix (GUIrilla, AgentNet, GroundCUA) and still misses macOS system surfaces that the demos use constantly: menu bar
extras, Control Center, the Dock, System Settings panes, sidebars, sheets and dialogs. The accessibility tree of the attended window does not contain most of these, so the grounder has
to. Public macOS data is small and often noisy (the GUIrilla label audit in `grounding-zoom.md` found about 10 percent wrong boxes), and `ml-train.md` already moved the mix toward
general data to avoid losing breadth (ScreenSpot-v2 and Pro stay standing evals). Rendered data gives exact boxes for free and can carry the one thing no public set has: hard negatives.

Rendering, no screen capture of the user's Mac (nothing leaves the machine, nothing in the foreground):
- Procedural renderer in Python (Pillow, or SVG to PNG) from layout descriptions. Each layout is a tree of elements with `role`, `label`, `box`, so the label (the target text) and the
  box come from the tree, not from a model.
- Surfaces: menu bar with extras (Wi-Fi, battery, Control Center, clock, Spotlight) and an open menu; Control Center panel (tiles, sliders, expanded Wi-Fi and Sound pages); Notification
  Center; Dock (sizes, magnification off, running dots, folders); Finder windows with sidebar, toolbar, list and icon views; System Settings (sidebar, panes with switches, popups,
  sliders); sheets and alerts with default buttons; context menus; tab bars; Safari-like toolbar; Messages-like chat list. Reference geometry comes from the open macOS HIG measurements
  and from the AX frames of our own app windows (read locally, labels only used as vocabulary).
- Variation: logical resolutions 1280x800, 1440x900, 1512x982, 1728x1117, 2560x1440 at 1x and 2x, light and dark, accent colours, translucency and wallpaper behind menus, font sizes,
  language of the labels (English first; the user's names for things, such as "command centre", as instruction paraphrases, not as labels), window overlap and a second window behind.
- Instructions: the label plus a role word ("the Wi-Fi icon in the menu bar"), as the planner writes it (`screen:<description>`), with the speech-to-text noise the demos show
  (sound-alike spellings, fillers removed by `describe`), and per role prefixes of `pointer-grounding.md` (drag start/end, scroll area, hover target).
- Labels: the point (box centre) and the box; scored with the existing point-in-box evaluation.
- Hard negatives (the missing piece, per the research notes: Jedi's 2.6M wrong-screenshot refusals gave 7.4 percent on OSWorld-G, so random negatives do not transfer): the same
  screenshot with an instruction naming a control that is absent but plausible (the Bluetooth tile on a Mac without it, "Wi-Fi" with Wi-Fi off and the item removed), a disabled control,
  and two equal candidates ("the second Close button" absent). Target output for these is a refusal token the agent already treats as "ask". Needs a small change in the grounder
  training prompt and in `eval_ground.py` (a `not_found` outcome); the agent side is ready (an out-of-capture or missing point is a question).
- Mix and size: start with 30k positives and 10k hard negatives, about 25 percent of a grounder mix so the public-set evals do not regress (`ground_mix_v2.json` is the base; ScreenSpot-v2
  and Pro slices stay in the supervisor metric as in `ml-train.md`). Held-out: whole layout families (one surface type never seen), not random rows, so the eval measures transfer.
- Real validation set: the labelled debug records of section 3 (the user's own demos) plus the clean GUIrilla test set; the synthetic set is never used for model selection alone.

Order of work: (1) renderer and 500 rows to look at and run the current adapter on (laptop host, a few requests, no training); (2) the base-versus-adapter score on synthetic surfaces
tells whether a gap exists before any training; (3) only then add the rows to the next grounder config; (4) calibrate `agree` and, if worth it, N-sample dispersion on the real records.
No GPU job belongs to this plan until (2) shows a gap; training slots stay under the `ml-train` workstream's scheduling.

## 6. Menu bar and system UI without pixels

A shorter path for the targets that hurt most in the demos: "command centre", "control center", "notification centre", "wifi in the menu bar" are system UI whose items the attended
window's tree never contains. `spec/os_terms/macos.json` already maps such phrases to settings panes and key presses (`nf-osterms`). Where a direct route exists the agent should use it
and never ground; where it does not, the menu bar items of `SystemUIServer` and `ControlCenter` are readable through accessibility (AXMenuBarItem) and can be added to the element
list the matcher sees. That is an executor extra, not done: the `ui_tree` and `screen_capture` schemas are shared by the three executors and pinned by the spec conformance tests, so it needs a spec version.
Proposed shape (for the spec owner): `ui_tree` gets an optional `scope` (`window`, the default, or `menubar`); `menubar` walks `AXMenuBar` of the front app plus the `AXExtrasMenuBar` of
`SystemUIServer` and `ControlCenter` (frames and `AXMenuBarItem` titles only, read-only, no focus change) and returns the same `@x,y,w,h` lines with refs, so `locate` and the matcher
use it unchanged. The agent would read it only for a target the window tree does not hold.

## 7. Risks

- The agreement check cannot catch a consistent wrong answer (both passes land on the same wrong element). AX confirmation and the label fit reduce it; the calibrated sweep and the
  hard-negative data are what address it.
- `describe` removes words by list. A request whose target starts with a verb word ("open" in "open source") loses it. The list is short and tested; the record keeps the original
  request, so such cases show up in review.
- A question costs a turn. Ask rate is tracked next to precision so the policy is not tuned into never clicking.
