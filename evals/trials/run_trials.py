#!/usr/bin/env python3
"""NightFoll trial runner.

Modes
  auto    run setup, send the task's tool calls to a platform executor over MCP stdio, verify real state, clean up.
  human   run setup, print the request for the user to say, wait for Enter, verify, clean up.

Safety: tasks on a real platform change real state and may bring windows to the front, so they need --allow-real.
Disruptive tasks (Wi-Fi off, lock) also need --allow-disruptive. The mock platform touches nothing real.

Examples
  python3 evals/trials/run_trials.py --platform mock --exec "python3 evals/trials/mock_executor.py"
  python3 evals/trials/run_trials.py --platform macos --allow-real --exec .build/release/nf-exec-mac --task m05.volume_down
  python3 evals/trials/run_trials.py --platform macos --allow-real --mode human --task m09.settings_bluetooth
  python3 evals/trials/run_trials.py --platform macos --list
"""

import argparse
import base64
import json
import os
import queue
import re
import shlex
import string
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from checks import ACTIONS, CHECKS  # noqa: E402

REPORTS = HERE.parent / "reports"


class Unverifiable(Exception):
    pass


# ---------------------------------------------------------------- templating
class Fmt(string.Formatter):
    def convert_field(self, value, conversion):
        if conversion == "q":
            return shlex.quote(str(value))
        return super().convert_field(value, conversion)


FMT = Fmt()


def tostr(v):
    if isinstance(v, bool):
        return "true" if v else "false"
    return str(v)


def subst(value, env):
    """Replace $name tokens in a string argument with captured values."""
    if not isinstance(value, str):
        return value

    def rep(m):
        if m.group(1) not in env:
            raise KeyError(f"unknown variable ${m.group(1)}")
        return tostr(env[m.group(1)])
    return re.sub(r"\$(\w+)", rep, value)


def eval_expected(value, env):
    """'$tabs0-1' -> number; plain values pass through."""
    if isinstance(value, str):
        m = re.fullmatch(r"\$(\w+)([+-]\d+)?", value)
        if m:
            base = env[m.group(1)]
            return base + int(m.group(2)) if m.group(2) else base
    return value


# ---------------------------------------------------------------- shell access
class Shell:
    def __init__(self, platform, ssh=None, runner=None):
        self.platform = platform
        self.ssh = ssh
        self.runner = runner  # injectable for tests: fn(cmd) -> (rc, out)

    def run(self, cmd, timeout=30):
        if self.runner:
            return self.runner(cmd)
        if self.platform == "windows":
            enc = base64.b64encode(cmd.encode("utf-16-le")).decode()
            argv = ["powershell", "-NoProfile", "-NonInteractive", "-EncodedCommand", enc]
            if self.ssh and sys.platform != "win32":
                argv = ["ssh", "-o", "BatchMode=yes", self.ssh, " ".join(shlex.quote(a) if " " in a else a for a in argv)]
        else:
            argv = ["bash", "-c", cmd]
        try:
            p = subprocess.run(argv, capture_output=True, text=True, timeout=timeout)
        except (subprocess.TimeoutExpired, FileNotFoundError) as e:
            return 124, str(e)
        return p.returncode, (p.stdout if p.returncode == 0 else p.stdout + p.stderr).strip()


def parse(out, kind):
    out = out.strip()
    if kind == "int":
        return int(float(out))
    if kind == "float":
        return float(out)
    if kind == "bool":
        v = out.strip().lower()
        if v in ("true", "yes", "1"):
            return True
        if v in ("false", "no", "0"):
            return False
        raise ValueError(f"not a bool: {out!r}")
    if kind == "lines":
        return [x for x in out.splitlines() if x.strip()]
    if kind == "json":
        return json.loads(out)
    return out


def read_check(shell, name, args, env):
    spec = CHECKS.get(name, {}).get(shell.platform)
    if not spec:
        raise Unverifiable(f"no {name} check for {shell.platform}")
    cmd, kind = spec
    if args:
        cmd = FMT.format(cmd, **{k: subst(tostr(v), env) if isinstance(v, str) else v for k, v in args.items()})
    rc, out = shell.run(cmd)
    if rc != 0:
        raise Unverifiable(f"{name}: command failed ({out[:120]})")
    try:
        return parse(out, kind)
    except (ValueError, json.JSONDecodeError) as e:
        raise Unverifiable(f"{name}: cannot parse {out[:80]!r} ({e})")


def do_action(shell, name, args, env):
    cmd = ACTIONS[name].get(shell.platform)
    if not cmd:
        raise Unverifiable(f"no action {name} for {shell.platform}")
    vals = {k: subst(tostr(v), env) for k, v in args.items()}
    rc, out = shell.run(FMT.format(cmd, **vals), timeout=60)
    if rc != 0:
        raise RuntimeError(f"{name} failed: {out[:160]}")


# ---------------------------------------------------------------- operators
def compare(op, got, want, tol=None):
    if isinstance(want, (int, float)) and not isinstance(want, bool) and isinstance(got, str):
        try:
            got = float(got)
        except ValueError:
            return False
    if op == "eq":
        return got == want
    if op == "ne":
        return got != want
    if op == "ge":
        return got >= want
    if op == "le":
        return got <= want
    if op == "approx":
        return abs(got - want) <= (tol or 0)
    if op == "contains":
        if isinstance(got, list):
            return any(str(want).lower() in str(x).lower() for x in got)
        return str(want).lower() in str(got).lower()
    if op == "not_contains":
        return not compare("contains", got, want)
    if op == "truthy":
        return bool(got)
    raise ValueError(f"unknown op {op}")


# ---------------------------------------------------------------- MCP stdio client
class McpClient:
    def __init__(self, cmd, env=None):
        self.p = subprocess.Popen(shlex.split(cmd), stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, bufsize=1, env=env)
        self.q = queue.Queue()
        self.n = 0
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.p.stdout:
            line = line.strip()
            if line:
                try:
                    self.q.put(json.loads(line))
                except ValueError:
                    pass
        self.q.put(None)

    def _send(self, obj):
        self.p.stdin.write(json.dumps(obj) + "\n")
        self.p.stdin.flush()

    def request(self, method, params=None, timeout=30):
        self.n += 1
        self._send({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params or {}})
        end = time.time() + timeout
        while True:
            try:
                msg = self.q.get(timeout=max(0.01, end - time.time()))
            except queue.Empty:
                raise TimeoutError(f"{method} timed out after {timeout}s")
            if msg is None:
                raise RuntimeError("executor exited")
            if msg.get("id") == self.n:
                if "error" in msg:
                    raise RuntimeError(f"{method}: {msg['error']}")
                return msg["result"]

    def start(self):
        self.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "nf-trials", "version": "1"}})
        self._send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def call(self, name, args, timeout=30):
        t0 = time.perf_counter()
        res = self.request("tools/call", {"name": name, "arguments": args}, timeout)
        dt = time.perf_counter() - t0
        out = res.get("structuredContent")
        if out is None:
            for c in res.get("content", []):
                if c.get("type") == "text":
                    try:
                        out = json.loads(c["text"])
                    except ValueError:
                        out = {"ok": not res.get("isError"), "summary": c["text"][:200]}
                    break
        out = out or {"ok": not res.get("isError")}
        return out, dt

    def close(self):
        try:
            self.p.stdin.close()
            self.p.wait(timeout=3)
        except Exception:
            self.p.kill()


# ---------------------------------------------------------------- planner mode
def plan_from_endpoint(url, model, request, platform, kwargs):
    sys.path.insert(0, str(HERE.parent / "harness"))
    from nf_eval.client import Endpoint, parse_message
    from nf_eval.runner import build_messages
    from nf_eval.spec import PROMPT_PATH, load_spec, openai_tools
    ep = Endpoint(url, model, chat_template_kwargs=kwargs)
    row = {"text": request, "context": {}}
    resp, dt, err = ep.chat(build_messages(row, platform, PROMPT_PATH.read_text()), openai_tools(load_spec(), platform))
    if resp is None:
        raise RuntimeError(f"planner failed: {err}")
    calls, bad, _, _ = parse_message(resp)
    return calls, dt


# ---------------------------------------------------------------- task execution
def run_steps(steps, shell, env, ask, label):
    for st in steps:
        if "capture" in st:
            env[st["as"]] = read_check(shell, st["capture"], st.get("args", {}), env)
        elif "action" in st:
            do_action(shell, st["action"], st.get("args", {}), env)
        elif "manual" in st:
            ask(f"[{label}] {st['manual']}  (press Enter when done)")


def verify(task, shell, env, human_ask=None):
    results = []
    for v in task.get("verify", []):
        want = eval_expected(v.get("value"), env)
        try:
            got = read_check(shell, v["check"], v.get("args", {}), env)
            ok = compare(v["op"], got, want, v.get("tol"))
            results.append({"check": v["check"], "args": v.get("args", {}), "op": v["op"], "want": want, "got": got, "ok": ok})
        except Unverifiable as e:
            results.append({"check": v["check"], "unverifiable": str(e), "ok": None})
    if not task.get("verify") or any(r["ok"] is None for r in results):
        if human_ask and task.get("verify_manual"):
            ans = human_ask(task["verify_manual"] + " [y/n] ").strip().lower()
            results.append({"check": "manual", "ok": ans.startswith("y"), "prompt": task["verify_manual"]})
    return results


def status_of(results):
    if not results:
        return "unverified"
    if any(r["ok"] is False for r in results):
        return "fail"
    if any(r["ok"] is None for r in results):
        return "unverified"
    return "pass"


def run_task(task, args, shell, mcp, workdir):
    env = {"workdir": workdir}
    rec = {"id": task["id"], "title": task["title"], "request": task["request"], "mode": args.mode, "status": None, "executor": [], "verify": []}
    ask = (lambda p: input(p)) if args.mode == "human" else (lambda p: print("  (manual step skipped in auto mode) " + p) or "")
    t0 = time.perf_counter()
    try:
        run_steps(task.get("setup", []), shell, env, ask, "setup")
    except Exception as e:
        rec.update(status="setup_failed", error=str(e))
        return rec
    try:
        if args.mode == "human":
            print(f"\n  SAY: \"{task['request']}\"")
            t_say = time.perf_counter()
            input("  press Enter once nightfoll has finished (or after about 5 s)... ")
            rec["human_wait_s"] = round(time.perf_counter() - t_say, 1)
        else:
            calls = task["calls"]
            if args.planner_url:
                calls, pdt = plan_from_endpoint(args.planner_url, args.planner_model, task["request"], task["platform"], json.loads(args.chat_template_kwargs) if args.chat_template_kwargs else None)
                rec["planner"] = {"calls": calls, "latency_s": round(pdt, 3), "matches_expected": calls == task["calls"]}
            for c in calls:
                out, dt = mcp.call(c["tool"], c.get("args", {}))
                rec["executor"].append({"tool": c["tool"], "args": c.get("args", {}), "ok": bool(out.get("ok")), "summary": out.get("summary"), "error": out.get("error"), "latency_s": round(dt, 4)})
        time.sleep(args.settle)
        rec["verify"] = verify(task, shell, env, ask if args.mode == "human" else None)
        st = status_of(rec["verify"])
        if st == "pass" and any(not e["ok"] for e in rec["executor"]):
            st = "pass_with_executor_error"
        if st == "fail" and any(not e["ok"] for e in rec["executor"]):
            st = "executor_error"
        rec["status"] = st
    except Exception as e:
        rec.update(status="error", error=f"{type(e).__name__}: {e}")
    finally:
        rec["total_s"] = round(time.perf_counter() - t0, 3)
        if not args.no_cleanup:
            try:
                run_steps(task.get("cleanup", []), shell, env, ask, "cleanup")
            except Exception as e:
                rec["cleanup_error"] = str(e)
    return rec


def needs_met(task, shell):
    for app in task.get("needs", []):
        if shell.platform == "macos":
            rc, _ = shell.run(f"open -Ra {shlex.quote(app)}")
            if rc != 0:
                return False
    return True


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--platform", choices=["macos", "windows", "mock"], required=True)
    ap.add_argument("--mode", choices=["auto", "human"], default="auto")
    ap.add_argument("--exec", dest="exec_cmd", help="executor command line (MCP over stdio), auto mode only")
    ap.add_argument("--task", action="append", help="task id (repeatable); default all non-disruptive")
    ap.add_argument("--tag", action="append")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--allow-real", action="store_true", help="required for macos and windows: tasks change real state")
    ap.add_argument("--allow-disruptive", action="store_true")
    ap.add_argument("--no-cleanup", action="store_true")
    ap.add_argument("--settle", type=float, default=0.8, help="seconds between executor reply and state read")
    ap.add_argument("--ssh", help="user@host to run Windows checks over ssh from a Mac")
    ap.add_argument("--planner-url"); ap.add_argument("--planner-model", default="default"); ap.add_argument("--chat-template-kwargs")
    ap.add_argument("--out", help="report path (default evals/reports/trials-<platform>-<time>.json)")
    args = ap.parse_args(argv)

    data = json.loads((HERE / "tasks" / f"{args.platform}.json").read_text())
    tasks = data["tasks"]
    if args.task:
        tasks = [t for t in tasks if t["id"] in args.task]
    if args.tag:
        tasks = [t for t in tasks if set(args.tag) & set(t.get("tags", []))]
    if args.list:
        for t in tasks:
            print(f"{t['id']:26} {'D' if t.get('disruptive') else ' '} {t['request']!r}  ({t['title']})")
        return 0
    if args.platform != "mock" and not args.allow_real:
        print("Refusing: real-platform trials change system state and can bring windows to the front. Re-run with --allow-real when ready.", file=sys.stderr)
        return 2
    if not args.allow_disruptive:
        tasks = [t for t in tasks if not t.get("disruptive")]
    if args.mode == "auto" and not args.exec_cmd:
        print("auto mode needs --exec", file=sys.stderr)
        return 2

    shell = Shell(args.platform, args.ssh)
    mcp = None
    if args.mode == "auto":
        mcp = McpClient(args.exec_cmd, env=os.environ.copy())
        mcp.start()
    results = []
    with tempfile.TemporaryDirectory(prefix="nf-trial-") as wd:
        for t in tasks:
            print(f"- {t['id']}: {t['request']!r}", flush=True)
            if not needs_met(t, shell):
                rec = {"id": t["id"], "title": t["title"], "status": "skipped_missing_app"}
            else:
                rec = run_task(t, args, shell, mcp, wd)
            print(f"    {rec['status']}" + (f"  ({rec.get('total_s')}s)" if rec.get("total_s") else ""), flush=True)
            results.append(rec)
    if mcp:
        mcp.close()
    counts = {}
    for r in results:
        counts[r["status"]] = counts.get(r["status"], 0) + 1
    summary = {"platform": args.platform, "mode": args.mode, "when": time.strftime("%Y-%m-%dT%H:%M:%S"), "counts": counts, "results": results}
    out = Path(args.out) if args.out else REPORTS / f"trials-{args.platform}-{time.strftime('%Y%m%d-%H%M%S')}.json"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(summary, indent=1) + "\n")
    print(json.dumps(counts), "->", out)
    return 0 if counts.get("pass", 0) == len(results) else 1


if __name__ == "__main__":
    sys.exit(main())
