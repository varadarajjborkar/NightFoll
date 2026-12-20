# Pointer grounding: who decides what, and the screen: ref contract

Status: design for the new-action training run (ws/newaction-train, 2026-12-20). The training data, configs and evals follow this document. The agent side (step 3 below) is not
built yet and is the one thing the run needs from agent-core.

## 1. What the agent does today

- The planner (text model) sees the request, the `[context]` block and, when perception is on, `ui_tree` refs. It has no screenshot. Its spec rule for the pointer tools is
  "ref from ui_tree when there is one, else screen coordinates" (`spec/tools.json` conventions, `nf-planner/src/context.rs`).
- The grounder (Holo-3.1-4B) is called in exactly one place: `Agent::vision_click` (`agent/crates/nightfoll-agent/src/agent.rs`), reached from the screen route
  (`agent/crates/nightfoll-agent/src/agent/perception.rs`, `screen_route`) for "click, select or open <thing on screen>" when no accessibility ref fits. It sends the whole
  utterance as the instruction through `nf_grounder::ground_prompt` (the Holo localisation prompt, answer `{"x": int, "y": int}` in 0..1000), converts with
  `screen = origin + point * screen_per_pixel` (the fields of the `screen_capture` result) and issues a plain `ui_click`.
- Nothing resolves the endpoints of a `ui_drag`, the point of a `ui_scroll` or the target of a `ui_move`. A planner that must drag something that is not in `ui_tree` can only
  invent coordinates, which it cannot know. So the new tools work today only with refs or with coordinates the user dictates.

## 2. Split of work

| Question | Model | Learns |
|---|---|---|
| Is a pointer tool the right answer, which one, with which `modifiers`, `hold_ms`, `button`, `dx`/`dy`, and what is the target called? | planner v3 | tool choice and a short description of each target, from the request text only |
| Where on this screenshot is that target (start of a drag, end of a drag, scroll area, hover target)? | grounder na_v3 | pixel position from a screenshot and the description |

Timing, modifiers, buttons and amounts are not visible in a screenshot, so they are planner decisions and need no images: the synthetic data for holds and modifier clicks is
text only (`ml/train/nf_train/nf_newaction.py`, tagged `synthetic`). The grounder gets real screenshots with real endpoints.

## 3. The contract

When the target is not in `ui_tree` and the user gave no coordinates, the planner writes a spec-valid call whose ref is `screen:` plus a description:

```
ui_drag   {"from_ref": "screen:drag the volume slider to 75", "to_ref": "screen:drag the volume slider to 75"}
ui_scroll {"ref": "screen:the comments section", "dy": 5}
ui_move   {"ref": "screen:the profile icon", "hold_ms": 1500}
ui_click  {"ref": "screen:the Docs link", "modifiers": ["cmd"]}       also hold_ms and button
```

The description is the request with openers and closers removed. For a drag it is the same whole phrase at both ends (the grounder is told which end it wants). `ref` is a free string
in the spec, so the call validates; an executor that receives an unresolved `screen:` ref fails the call with "unknown ref", it never clicks somewhere by accident.

The agent resolves each `screen:` ref before the safety gate and the executor, with one `screen_capture` per request (reused for all refs of the call):

| ref | grounder instruction (after the usual localisation prompt) |
|---|---|
| `from_ref` of `ui_drag` | `Start point of the drag: <description>` |
| `to_ref` of `ui_drag` | `End point of the drag: <description>` |
| `ref` of `ui_scroll` | `Scroll area: <description>` |
| `ref` of `ui_move` | `Hover target: <description>` |
| `ref` of `ui_click` | `<description>` (the plain click instruction, unchanged) |

The answer is converted exactly as in `vision_click` (`origin + point * screen_per_pixel`, same snapping rules) and written back as `from_x`, `from_y`, `to_x`, `to_y` or `x`, `y`; the
ref is removed (never both for one end). Rules: a parse failure, an empty answer or a point outside the capture makes the agent ask a short question and call nothing; the safety
gate and `describe_call` see the resolved call plus the description ("Drag <description>"); a request that already has a ref from `ui_tree` keeps it. If the planner emits
coordinates for a target it could not know, that is a planner defect counted by the `bare_coordinates` metric of `eval_newaction.py`.

Prompt: no change is required, the adapters learn the convention from data. Optional later: one sentence in `nf-planner/src/context.rs` ("for something not in ui_tree, pass ref
`screen:` plus a short description; the agent finds it on screen"), added to the training system text at the same time, never in one place only.

## 4. What is trained and how it is scored

- Grounder rows (`ml/data/mix/build_newaction_mix.py`): one row per endpoint, the instruction strings of the table above, the answer unchanged. DragOn gives boxes; every other
  source gives a point, stored as a tolerance box centred on it (drag max(8 px, 1.0 percent of the long side), hover max(10 px, 1.5 percent), scroll area max(20 px, 8 percent)), so the
  existing point-in-box evaluation is a tolerance check and the training target is the labelled point.
- Planner rows (`nf_newaction.py`, `build_newaction_data.py`): synthetic templates over a train part and a held-out part of the vocabulary and wording, real instructions of the
  train tasks (held-out units excluded), control rows (select all, "scroll down", "set the volume to 75 percent", coordinates the user said) that must keep their old form, ask-first rows from the existing sets.
- Scores: grounder drag pair accuracy (both ends inside), per role, per source and per platform, median error as a share of the long side; planner tool, args, exact,
  wrong_action and bare_coordinates per category (`eval_newaction.py`).

## 5. Not covered

Curved or multi-point `path` (no coordinates a planner can know; only ScreenDrag has real paths and its licence is unstated, so it is eval and path-shape calibration only), Android
swipes and long presses (GUI-Odyssey rows are reserved for the android workstream, which has its own executor and screenshot geometry), and key chords held during a drag.
