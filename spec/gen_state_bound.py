#!/usr/bin/env python3
"""Generate spec/tools.json (0.5.0, state-bound actions) from spec/versions/tools.0.4.0.json.

0.5.0 is additive over 0.4.0 and changes nothing a 0.4.0 caller sends or reads:

* the tools that act on a place on the screen gain an optional `continues` flag (a multi-step gesture
  on one observation) and an optional `state_id` argument: the id of the
  observation (a `ui_tree` or `screen_capture` result) the action was planned on. An executor that
  sees a stale id refuses the call with `outcome.status = "stale_state"` instead of acting;
* observation results (`ui_tree`, `screen_capture`) gain `state_id`;
* mutating results gain an `outcome` object that reports admission, grounding, dispatch and
  verification as separate facts (see `result_shape.outcome` and `conventions.state_binding`).

`error_codes` is unchanged on purpose: a refused stale call is `ok: false` with `error.code`
"failed", so executors and agents that know only the six codes keep working. Run from the repo
root, then regenerate the macOS executor's embedded copy:

    python3 -I spec/gen_state_bound.py
    python3 -I exec/mac/scripts/gen_spec.py
"""
import copy
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "spec" / "versions" / "tools.0.4.0.json"
OUT = ROOT / "spec" / "tools.json"

# Tools that act on a place on the screen, or on whatever has focus: they accept state_id.
BOUND_TOOLS = ["ui_click", "ui_move", "ui_drag", "ui_scroll", "ui_swipe", "ui_type", "ui_key"]

STATE_ID = {
    "type": "string",
    "description": "id of the observation (the state_id of a ui_tree or screen_capture result) this action was planned on. The executor refuses the action with outcome.status stale_state when the screen may have changed since: another action ran, the observation expired, the front app or window changed, the screen turned off or locked. Observe again and re-plan. Optional: without it a ref is still checked against the ui_tree that produced it.",
}

CONTINUES = {
    "type": "boolean",
    "default": False,
    "description": "this call continues the previous call's gesture on the same observation (the second click of a click-click move, the next step of one plan the planner made on one screen): the executor skips the check that an action ran since the observation, but still checks the front app, window, geometry, age and that the screen is on and unlocked. Set by the agent, never by the planner.",
}

OUTCOME = {
    "status": "dispatched | refused | stale_state | failed | uncertain. stale_state: not run, the observation is out of date (see reason and observe_again). uncertain: input may have reached the device but the call did not finish cleanly",
    "admitted": "boolean; the call passed validation and the freshness check",
    "grounded": "boolean or null; the target (ref or point) resolved to a place on the screen; null when the action has no target",
    "dispatched": "true, false or null (unknown: do not assume nothing happened)",
    "verified": "false for every executor: dispatch and native acceptance are not application-level verification; the agent verifies from a fresh observation",
    "state_id": "the observation the action was bound to, when one was given or implied",
    "epoch_before": "integer; the executor's resource epoch when the call was admitted",
    "epoch_after": "integer; the epoch after the call (it advances whenever input may have been dispatched, also when the call failed or timed out)",
    "reason": "stale_state only: epoch | expired | unknown_state | app_changed | window_changed | geometry_changed | screen_off | keyguard | no_observation",
    "observe_again": "stale_state only: true; take a new observation before any location-bound action",
}

CONVENTION = (
    "Actions are bound to the observation they were planned on (0.5.0). ui_tree and screen_capture "
    "results carry state_id. The executor keeps a resource epoch that advances whenever input may "
    "have been dispatched (also on a failed or uncertain call), so an observation made before an "
    "action is stale for every later one. ui_click, ui_move, ui_drag, ui_scroll, ui_swipe, ui_type "
    "and ui_key accept state_id; a call that targets a place (ref, x and y, from_ref, to_ref) with "
    "an observation that is stale is refused (ok false, error.code failed, outcome.status "
    "stale_state, outcome.observe_again true) and nothing is sent. Before it dispatches, the executor "
    "also takes a cheap freshness check that never re-reads the whole UI: the front app and window, "
    "the screen geometry, and whether the screen is on and unlocked (Android) or the front app pid "
    "and target window frame (macOS). A screen that is off or locked refuses every action that "
    "needs a screen, bound or not. Android refs die with the epoch (they are screen positions); "
    "macOS refs address live accessibility elements and are checked against the front app only. "
    "continues: true marks the next step of one gesture on one observation (the second click of a "
    "click-click move) and skips only the epoch check. Native acceptance is not application-level verification: "
    "outcome.verified is always false and the agent confirms the effect from a fresh observation."
)


def main() -> None:
    spec = json.loads(SRC.read_text())
    out = copy.deepcopy(spec)
    out["version"] = "0.5.0"
    for t in out["tools"]:
        if t["name"] in BOUND_TOOLS:
            props = t["input_schema"]["properties"]
            assert "state_id" not in props, t["name"]
            props["state_id"] = copy.deepcopy(STATE_ID)
            props["continues"] = copy.deepcopy(CONTINUES)
    names = {t["name"] for t in out["tools"]}
    assert set(BOUND_TOOLS) <= names
    out["result_shape"]["state_id"] = (
        "optional string; on ui_tree and screen_capture results, the id of this observation"
    )
    out["result_shape"]["outcome"] = copy.deepcopy(OUTCOME)
    out["conventions"]["state_binding"] = CONVENTION
    OUT.write_text(json.dumps(out, indent=2, ensure_ascii=False) + "\n")
    print(f"wrote {OUT.relative_to(ROOT)}: {len(out['tools'])} tools, version {out['version']}")


if __name__ == "__main__":
    main()
