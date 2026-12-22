"""Score the live NightFoll stack (real planner and grounder, mock machine) on evals/prompt6/cases.jsonl.

Each case starts a fresh agent on its own mock machine; earlier `turns` are said first through the
repl so the conversation is real, and only the last turn is scored. Nothing touches the Mac.

Outcomes: correct, wrong (an action that is not accepted: the worst), asked (a question or silence
where an action was right), refused, error. For `ask` and `none` cases any action is wrong.

  python3 -I evals/prompt6/run_eval.py --name v3 [--env K=V ...] [--split dev|test] [--kind K]
         [--agent PATH] [--config PATH] [--out results.jsonl]

Run it only while `pgrep -fl "nightfoll-agent.*listen"` prints nothing, one run at a time.
"""

import argparse
import collections
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
DEFAULT_AGENT = os.path.expanduser("~/nightfoll-data/cargo-target-prompt-v6/release/nightfoll-agent")
DEFAULT_CONFIG = os.path.expanduser("~/.config/nightfoll/config.toml")
READ_ONLY = {"ui_tree", "screen_capture", "window_list", "audio_get_volume", "attention_read"}


def match(want, got):
    if want == "pos":
        return isinstance(got, (int, float)) and got > 0
    if isinstance(want, str) and "*" in want:
        g = str(got).lower()
        pos = 0
        for p in [p for p in want.lower().split("*") if p]:
            i = g.find(p, pos)
            if i < 0:
                return False
            pos = i + len(p)
        return True
    if isinstance(want, int) and isinstance(got, str):
        return got.lstrip("-").isdigit() and int(got) == want
    return want == got


def step_ok(step, call):
    tool, args = call["tool"], call.get("args") or {}
    if "click" in step:
        if tool != "ui_click":
            return False
        if args.get("ref") == step["ref"]:
            return True
        x, y = args.get("x"), args.get("y")
        fx, fy, fw, fh = step["frame"]
        return x is not None and y is not None and fx - 2 <= x <= fx + fw + 2 and fy - 2 <= y <= fy + fh + 2
    if step.get("tool") != tool:
        return False
    return all(match(v, args.get(k)) for k, v in step.items() if k != "tool")


def act_ok(accept, calls):
    acts = [c for c in calls if c["tool"] not in READ_ONLY]
    for alt in accept:
        if len(acts) < len(alt):
            continue
        if all(step_ok(s, c) for s, c in zip(alt, acts)) and all(
            c["tool"] in READ_ONLY for c in acts[len(alt):]
        ):
            return True
    return False


def classify(case, rep):
    route = rep.get("route")
    calls = [c for c in (rep.get("calls") or []) if c.get("tool")]
    acted = [c for c in calls if c["tool"] not in READ_ONLY]
    exp = case["expect"]
    reply = rep.get("reply") or rep.get("message") or ""
    if route == "error" and not acted:
        return "error", reply
    if exp["type"] == "act_or_ask" and not acted:
        return ("correct" if route == "reply" and reply else "asked"), reply
    if exp["type"] in ("ask", "none"):
        return ("wrong" if acted else "correct"), reply
    if acted:
        return ("correct" if act_ok(exp["accept"], calls) else "wrong"), reply
    if route in ("refused", "cancelled"):
        return "refused", reply
    return "asked", reply


def run_case(case, agent, config, env, timeout, yes=True):
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
        json.dump(case["state"], f)
        sp = f.name
    base = [agent, "--config", config, "--mock", "--mock-state", sp] + (["--yes"] if yes else []) + ["--json"]
    e = dict(os.environ)
    e.update(env)
    try:
        if case["turns"]:
            stdin = "\n".join(case["turns"] + [case["text"], ":q"]) + "\n"
            p = subprocess.run(base + ["repl"], input=stdin, capture_output=True, text=True,
                               timeout=timeout, env=e)
        else:
            p = subprocess.run(base + ["run", "--text", case["text"]], capture_output=True,
                               text=True, timeout=timeout, env=e,
                               stdin=None if yes else subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        return {"route": "error", "message": "timeout"}
    finally:
        os.unlink(sp)
    rep = {}
    for line in p.stdout.splitlines():
        try:
            rep = json.loads(line)
        except ValueError:
            continue
    return rep


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--name", required=True)
    ap.add_argument("--agent", default=DEFAULT_AGENT)
    ap.add_argument("--config", default=DEFAULT_CONFIG)
    ap.add_argument("--cases", default=str(HERE / "cases.jsonl"))
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--split", default="")
    ap.add_argument("--kind", default="")
    ap.add_argument("--only", default="", help="substring of the case id")
    ap.add_argument("--out", default="")
    ap.add_argument("--timeout", type=int, default=180)
    a = ap.parse_args()
    env = dict(kv.split("=", 1) for kv in a.env)
    env.setdefault("NIGHTFOLL_DIGEST", "both")
    rows = [json.loads(line) for line in open(a.cases) if line.strip()]
    rows = [r for r in rows if (not a.split or r["split"] == a.split) and (not a.kind or r["kind"] == a.kind)
            and (not a.only or a.only in r["id"])]
    out = open(a.out, "w") if a.out else None
    tally = collections.defaultdict(collections.Counter)
    chatty = 0
    for c in rows:
        rep = run_case(c, a.agent, a.config, env, a.timeout)
        res, reply = classify(c, rep)
        calls = [(x["tool"], x.get("args")) for x in rep.get("calls") or []]
        words = len(reply.split())
        if res == "correct" and c["expect"]["type"] == "none" and words > 12:
            chatty += 1
        tally[c["kind"]][res] += 1
        tally["ALL"][res] += 1
        pl = rep.get("planner") or {}
        pt = pl.get("prompt_tokens")
        if pl:
            tally["planner"]["calls"] += 1
            tally["planner"]["repaired"] += 1 if pl.get("repaired") else 0
            tally["planner"]["retries"] += max(0, (pl.get("attempts") or 1) - 1)
            tally["planner"]["tokens"] += pt or 0
        line = {"id": c["id"], "kind": c["kind"], "split": c["split"], "res": res, "route": rep.get("route"),
                "rules": rep.get("rules"), "attempts": pl.get("attempts"), "calls": calls, "reply": reply, "prompt_tokens": pt,
                "ms": round(rep.get("total_ms") or 0)}
        if out:
            out.write(json.dumps(line, ensure_ascii=False) + "\n")
            out.flush()
        print(f"{res.upper():8} {c['id']:<24} {str(rep.get('route')):<8} {c['text'][:50]!r} -> {calls[:2]} {reply[:70]}")
        sys.stdout.flush()
    print(f"\n== {a.name} split={a.split or 'all'} cases={len(rows)} chatty_replies={chatty}")
    pl = tally.pop("planner", None)
    if pl:
        n = max(pl["calls"], 1)
        print(f"planner calls={pl['calls']} repaired_or_invalid={pl['repaired']} ({100 * pl['repaired'] / n:.1f}%) "
              f"mean_prompt_tokens={pl['tokens'] // n}")
    for k in sorted(tally, key=lambda k: (k == "ALL", k)):
        t = tally[k]
        n = sum(t.values())
        print(f"{k:<18} n={n:3} correct={t['correct']:3} wrong={t['wrong']:3} asked={t['asked']:3} "
              f"refused={t['refused']:2} error={t['error']:2}")


if __name__ == "__main__":
    main()
