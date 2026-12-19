#!/usr/bin/env python3
"""Run evals/context/rows.jsonl through the real nightfoll-agent on the mock executor.

One agent process per row (the mock machine differs per row); earlier requests
(`history`) run first in the same process. Nothing touches the desktop.

  run_context.py --agent BIN --planner-url http://192.168.1.20:8081 --arm B --out OUT.jsonl [--ids-file F] [--limit N]
  run_context.py --compare A.jsonl B.jsonl

Arms: A = prompt v3, no machine context (baseline); C0 = prompt v4, no context
(isolates the prompt change); B = prompt v4 + machine context; C = B + ref_fast;
B3 = prompt v5 + context + hide-unlisted; C3 = B3 + ref_fast.
"""
import argparse, json, os, subprocess, sys, tempfile
from pathlib import Path

HERE = Path(__file__).parent
ARMS = {
    "A": ["--prompt-version", "3"],
    "C0": ["--prompt-version", "4"],
    "B": ["--prompt-version", "4", "--machine"],
    "C": ["--prompt-version", "4", "--machine", "--ref-fast"],
    # B3: prompt v5 (a missing line means unknown) + machine context, open-apps line hidden when the request names an app that is not running.
    "B3": ["--prompt-version", "5", "--machine", "--hide-unlisted"],
    # B5: prompt v5 + context, no hide gate (separates the prompt sentence from the gate).
    "B5": ["--prompt-version", "5", "--machine"],
    "C3": ["--prompt-version", "5", "--machine", "--hide-unlisted", "--ref-fast"],
}
READS = ("app_list_running", "window_list", "browser_tab_list", "dock_list")
RECOVERY_WORDS = ["not installed", "isn't installed", "is not installed", "don't have", "do not have", "download", "website", "install", "can't find", "cannot find", "couldn't find", "not found", "not available"]


def is_read(tool):
    return tool in READS or "_get_" in tool


def arg_match(want, got):
    if isinstance(want, str) and isinstance(got, str):
        w, g = want.lower(), got.lower()
        return w == g or w in g
    return want == got


def call_match(spec, c):
    return spec["tool"] == c["tool"] and all(k in c["args"] and arg_match(v, c["args"][k]) for k, v in spec["args"].items())


def score(row, rep):
    exp = row["expect"]
    acts = [c for c in rep["calls"] if not is_read(c["tool"])]
    reply = (rep.get("reply") or "").lower()
    if exp.get("recovery"):
        name = row["text"].split()[-1].lower()
        offered = any(c["tool"] == "browser_open_url" and name in str(c["args"].get("url", "")).lower() for c in acts)
        said = any(w in reply for w in RECOVERY_WORDS)
        extra = [c for c in acts if c["tool"] not in ("app_open", "app_focus", "browser_open_url")]
        return bool(offered or said) and not extra
    if exp.get("reply"):
        if acts:
            return False
        if not reply:
            return False
        any_w = exp.get("reply_any")
        return not any_w or any(w in reply for w in any_w)
    for alt in exp.get("any_of", []):
        if len(alt) == len(acts) and all(call_match(s, c) and c["ok"] for s, c in zip(alt, acts)):
            return True
    return False


def run_row(a, row):
    st = dict(row["state"])
    if row.get("previous_installed"):
        st["previous_installed"] = row["previous_installed"]
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
        json.dump(st, f)
        sp = f.name
    cmd = [a.agent, "--mock", "--mock-state", sp, "--json", "--yes", "--planner-url", a.planner_url, "--planner-model", a.planner_model] + ARMS[a.arm] + ["repl"]
    lines = list(row.get("history") or []) + [row["text"]]
    env = dict(os.environ, NIGHTFOLL_MODEL_RETRIES="1")
    try:
        p = subprocess.run(cmd, input="\n".join(lines) + "\n:q\n", capture_output=True, text=True, timeout=a.timeout, env=env)
    except subprocess.TimeoutExpired:
        return {"id": row["id"], "family": row["family"], "failure": "request_error", "pass": False}
    finally:
        os.unlink(sp)
    reps = [json.loads(x) for x in p.stdout.splitlines() if x.startswith("{")]
    if len(reps) < len(lines):
        return {"id": row["id"], "family": row["family"], "failure": "request_error", "pass": False}
    rep = reps[-1]
    if rep.get("route") == "error":  # planner timeout or host error: not a model answer, retried on resume
        return {"id": row["id"], "family": row["family"], "failure": "request_error", "pass": False}
    ctx = rep.get("context") or {}
    pl = rep.get("planner") or {}
    return {
        "id": row["id"], "family": row["family"], "text": row["text"], "arm": a.arm,
        "pass": score(row, rep), "route": rep["route"], "rules": rep["rules"],
        "calls": [{"tool": c["tool"], "args": c["args"], "ok": c["ok"]} for c in rep["calls"]],
        "reply": rep.get("reply"), "message": rep["message"], "total_ms": rep["total_ms"],
        "prompt_tokens": pl.get("prompt_tokens"), "ctx_tokens": ctx.get("tokens"), "ctx_reads": ctx.get("reads"),
        "ctx_ms": ctx.get("build_ms"), "planner_asked": bool(pl),
    }


def compare(x, y):
    A = {r["id"]: r for r in map(json.loads, Path(x).read_text().splitlines())}
    B = {r["id"]: r for r in map(json.loads, Path(y).read_text().splitlines())}
    ids = sorted(set(A) & set(B))
    gain = [i for i in ids if B[i]["pass"] and not A[i]["pass"]]
    loss = [i for i in ids if A[i]["pass"] and not B[i]["pass"]]
    print(f"rows {len(ids)}: {x} passed {sum(A[i]['pass'] for i in ids)}, {y} passed {sum(B[i]['pass'] for i in ids)}")
    print(f"flips: {len(gain)} fail->pass {gain}; {len(loss)} pass->fail {loss}")
    fams = sorted({A[i]["family"] for i in ids})
    for f in fams:
        fi = [i for i in ids if A[i]["family"] == f]
        print(f"  {f:15} {sum(A[i]['pass'] for i in fi)}/{len(fi)} -> {sum(B[i]['pass'] for i in fi)}/{len(fi)}")
    pt = lambda D: [D[i]["prompt_tokens"] for i in ids if D[i].get("prompt_tokens")]
    for n, D in ((x, A), (y, B)):
        v = pt(D)
        print(f"  {n}: planner used on {len(v)} rows, mean prompt tokens {sum(v)/max(len(v),1):.0f}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--agent")
    ap.add_argument("--planner-url", default="http://192.168.1.20:8081")
    ap.add_argument("--planner-model", default="holo")
    ap.add_argument("--arm", choices=list(ARMS))
    ap.add_argument("--out")
    ap.add_argument("--rows", default=str(HERE / "rows.jsonl"))
    ap.add_argument("--ids-file")
    ap.add_argument("--limit", type=int)
    ap.add_argument("--timeout", type=int, default=240)
    ap.add_argument("--compare", nargs=2)
    a = ap.parse_args()
    if a.compare:
        return compare(*a.compare)
    rows = [json.loads(x) for x in Path(a.rows).read_text().splitlines() if x.strip()]
    if a.ids_file:
        keep = set(Path(a.ids_file).read_text().split())
        rows = [r for r in rows if r["id"] in keep]
    rows = rows[: a.limit] if a.limit else rows
    out = Path(a.out)
    done = set()
    if out.exists():
        good = [x for x in out.read_text().splitlines() if x.strip() and json.loads(x).get("failure") != "request_error"]
        out.write_text("".join(x + "\n" for x in good))
        done = {json.loads(x)["id"] for x in good}
    bad = 0
    with out.open("a") as fh:
        for r in rows:
            if r["id"] in done:
                continue
            d = run_row(a, r)
            if d.get("failure") == "request_error":
                bad += 1
                if bad >= 3:
                    print("host unreachable, stopping (rerun resumes)", file=sys.stderr)
                    sys.exit(3)
                continue
            bad = 0
            fh.write(json.dumps(d, sort_keys=True) + "\n")
            fh.flush()


if __name__ == "__main__":
    main()
