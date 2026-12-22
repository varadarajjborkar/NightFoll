#!/usr/bin/env python3
"""Run demo_variants cases through the real agent (real planner and grounder, fake Mac).

    python3 evals/demo_variants/run.py --agent PATH --cases seed.jsonl dev.jsonl --out results.jsonl
    python3 evals/demo_variants/run.py --report results.jsonl [more.jsonl]

One `repl` process per case, so turns share the agent's session memory. Finished cases in --out are
skipped, so a run cut off by --max-seconds (the laptop queue wants short jobs) is continued by the
same command. Nothing on this Mac is touched: the executor is fake_exec.py.
"""
import argparse, hashlib, json, os, queue, re, subprocess, sys, tempfile, threading, time, tomllib
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from judge import judge  # noqa: E402

# Smoke runs without the model host: only rules that need no model can pass.
DEAD = os.environ.get("NF_NO_MODELS", "")
OUTCOMES = ["right", "false_action", "missed", "asked"]


def config(tmp):
    """The demo's config, minus everything that reads or writes the real machine."""
    user = tomllib.loads((Path.home() / ".config/nightfoll/config.toml").read_text())
    lines = []
    for name in ("planner", "grounder"):
        lines.append(f"[{name}]")
        over = {"base_url": DEAD} if DEAD else {}
        lines += [f"{k} = {json.dumps(v)}" for k, v in {**user[name], **over}.items() if not isinstance(v, dict)]
    lines += ["[executor]", f"path = {json.dumps(str(HERE / 'fake_exec.py'))}",
              "[pointer]", "record = false",
              "[cursor]", "agent_cursor = false",
              "[telemetry]", "enabled = false",
              "[safety.floor]", "enabled = true",
              "[safety.floor.input_yield]", "enabled = false",
              "[safety.floor.emergency_abort]", "enabled = false",
              "[safety.floor.proposals]", "confirm_empty_trash = true", "confirm_purchase = true"]
    path = Path(tmp) / "config.toml"
    path.write_text("\n".join(lines) + "\n")
    return path


def run_case(case, a, cfg, tmp):
    ctl, logf = Path(tmp) / "ctl.json", Path(tmp) / "log.jsonl"
    logf.write_text("")

    def declare(i):
        t = case["turns"][i]
        ctl.write_text(json.dumps({"turn": i, "say": t["say"], "world": t["world"]}))

    declare(0)
    env = dict(os.environ, NF_CTL=str(ctl), NF_LOG=str(logf), NIGHTFOLL_DIGEST="both", NIGHTFOLL_PROMPT6="B",
               # An empty home: the agent reads browser bookmarks and other personal files under it.
               NIGHTFOLL_AGENT_CURSOR="0", HOME=str(tmp))
    err = open(Path(tmp) / "stderr.txt", "w")
    p = subprocess.Popen([a.agent, "--config", str(cfg), "--yes", "--json", "repl"], stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, stderr=err, text=True, env=env)
    lines = queue.Queue()
    threading.Thread(target=lambda: [lines.put(x) for x in p.stdout] + [lines.put(None)], daemon=True).start()
    out = []
    try:
        for i, t in enumerate(case["turns"]):
            declare(i)
            p.stdin.write(t["say"].replace("<insult>", "rubbish") + "\n")
            p.stdin.flush()
            report, end = None, time.time() + 90
            while report is None:
                line = lines.get(timeout=max(1, end - time.time()))
                if line is None:
                    raise RuntimeError("agent exited: " + (Path(tmp) / "stderr.txt").read_text()[-300:])
                if line.startswith('{"trace_id"'):
                    report = json.loads(line)
            effects = [e for e in map(json.loads, logf.read_text().splitlines()) if e["turn"] == i]
            if not t.get("score", True):
                continue
            facts = t["world"].get("facts")
            v = judge(t["expect"], effects, report, facts)
            out.append({"id": case["id"], "turn": i, "split": case["split"], "family": case["family"],
                        "tags": case.get("tags", []), "kind": t["kind"], "say": t["say"], **v,
                        "harness_error": any(e.get("op") == "harness_error" for e in effects),
                        "route": report.get("route"), "reply": report.get("reply"),
                        "effects": [{k: v for k, v in e.items() if k not in ("turn", "facts")} for e in effects],
                        "ms": round(report.get("total_ms", 0))})
    finally:
        p.kill()
        p.wait()
        err.close()
    return out


def table(rows, out=print):
    def line(name, rs):
        n = len(rs)
        c = Counter(r["outcome"] for r in rs)
        fd = sum(r["false_done"] for r in rs)
        cells = " | ".join(f"{c[o]} ({100 * c[o] / n:.0f}%)" for o in OUTCOMES)
        out(f"| {name} | {n} | {cells} | {fd} ({100 * fd / n:.0f}%) |")

    for split in sorted({r["split"] for r in rows}):
        rs = [r for r in rows if r["split"] == split]
        out(f"\n**{split}**\n\n| set | utterances | right | false action | missed | asked needlessly | false \"done\" |")
        out("|---|---|---|---|---|---|---|")
        line("all", rs)
        for tag in ("alien", "trail"):
            sub = [r for r in rs if tag in r["tags"]]
            if sub:
                line(tag, sub)
        by = defaultdict(list)
        for r in rs:
            by["no action wanted" if r["kind"] in ("remark", "question") else r["kind"]].append(r)
        for k in sorted(by):
            line(f"kind: {k}", by[k])


def report(paths, patterns=True):
    rows = [json.loads(x) for p in paths for x in open(p) if x.startswith("{")]
    rows = [r for r in rows if "outcome" in r]
    table(rows)
    if patterns:
        print("\nTen most common failures:")
        for (o, why), n in Counter((r["outcome"], r["why"]) for r in rows if r["outcome"] != "right").most_common(10):
            print(f"{n:5d}  {o}: {why}")
    bad = sum(r["harness_error"] for r in rows)
    if bad:
        print(f"WARNING: {bad} turns hit a harness error")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--agent")
    ap.add_argument("--cases", nargs="*", default=[])
    ap.add_argument("--out", default="results.jsonl")
    ap.add_argument("--max-seconds", type=float, default=0)
    ap.add_argument("--only", default="", help="regex on case id or family")
    ap.add_argument("--report", nargs="*")
    ap.add_argument("--quiet", action="store_true", help="held-out runs: print the score table only, no case text")
    ap.add_argument("--hard", action="store_true", help="cluttered, partly dark screens with our terminal peeking in")
    a = ap.parse_args()
    if a.hard:
        os.environ["NF_HARD"] = "1"
    if a.report:
        return report(a.report)
    cases = [json.loads(x) for p in a.cases for x in open(p) if x.strip()]
    if a.only:
        cases = [c for c in cases if re.search(a.only, c["id"] + " " + c["family"])]
    done = set()
    if os.path.exists(a.out):
        done = {json.loads(x).get("id") for x in open(a.out)}
    sha = hashlib.sha256(Path(a.agent).read_bytes()).hexdigest()
    print(f"agent sha256 {sha}")
    todo = [c for c in cases if c["id"] not in done]
    print(f"{len(cases)} cases, {len(todo)} to run")
    start, errors = time.time(), 0
    with tempfile.TemporaryDirectory() as tmp, open(a.out, "a") as f:
        cfg = config(tmp)
        for n, c in enumerate(todo):
            if a.max_seconds and time.time() - start > a.max_seconds:
                print(f"time budget reached, {len(todo) - n} cases left")
                break
            try:
                rows = run_case(c, a, cfg, tmp)
            except Exception as ex:
                errors += 1
                print(f"ERROR {c['id']}: {type(ex).__name__} {'' if a.quiet else ex}", flush=True)
                if errors >= 5:
                    sys.exit("five errors: is the model host up?")
                continue
            for r in rows:
                f.write(json.dumps(r) + "\n")
                if not a.quiet:
                    print(f"{r['outcome']:<13} {r['id']}.{r['turn']} {r['say'][:60]!r} {r['why']} [{r['ms']} ms]", flush=True)
            f.flush()
    report([a.out], patterns=not a.quiet)


if __name__ == "__main__":
    main()
