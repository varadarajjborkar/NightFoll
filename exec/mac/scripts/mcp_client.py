#!/usr/bin/env python3
"""Tiny MCP stdio client for nf-exec-mac: smoke runs and latency measurement.

  mcp_client.py list
  mcp_client.py call TOOL '{"arg": 1}' [TOOL '{"arg": 2}' ...]
  mcp_client.py bench --repeat 20 TOOL '{"arg": 1}' ...   (prints p50/p95 wall ms)

Environment: NF_EXEC_BIN overrides the server path; NF_EXEC_DRY_RUN=1 is passed through.
"""
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEFAULT_BIN = HERE.parent / ".build" / "debug" / "nf-exec-mac"


class Client:
    def __init__(self, binary):
        env = dict(os.environ)
        self.p = subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, env=env, text=True, bufsize=1)
        self.next_id = 1
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                "clientInfo": {"name": "nf-smoke", "version": "0"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, msg):
        self.p.stdin.write(json.dumps(msg) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        i = self.next_id
        self.next_id += 1
        self.send({"jsonrpc": "2.0", "id": i, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise RuntimeError("server closed stdout")
            msg = json.loads(line)
            if msg.get("id") == i:
                return msg

    def call(self, tool, args):
        t0 = time.perf_counter()
        resp = self.rpc("tools/call", {"name": tool, "arguments": args})
        ms = (time.perf_counter() - t0) * 1000
        if "error" in resp:
            return {"ok": False, "rpc_error": resp["error"]}, ms
        res = resp["result"]
        data = res.get("structuredContent") or json.loads(res["content"][0]["text"])
        return data, ms

    def close(self):
        try:
            self.p.stdin.close()
            self.p.wait(timeout=3)
        except Exception:
            self.p.kill()


def pairs(argv):
    out = []
    for i in range(0, len(argv), 2):
        out.append((argv[i], json.loads(argv[i + 1]) if i + 1 < len(argv) else {}))
    return out


def main():
    argv = sys.argv[1:]
    if not argv:
        print(__doc__)
        return 2
    binary = os.environ.get("NF_EXEC_BIN", str(DEFAULT_BIN))
    cmd = argv.pop(0)
    c = Client(binary)
    try:
        if cmd == "list":
            r = c.rpc("tools/list", {})
            for t in r["result"]["tools"]:
                print(t["name"])
        elif cmd == "call":
            for tool, args in pairs(argv):
                data, ms = c.call(tool, args)
                flag = "ok " if data.get("ok") else "ERR"
                extra = "" if data.get("ok") else " " + json.dumps(data.get("error", data))
                print(f"{flag} {tool:26s} {ms:7.1f} ms  {data.get('summary', '')}{extra}")
        elif cmd == "bench":
            n = 10
            if argv and argv[0] == "--repeat":
                n = int(argv[1])
                argv = argv[2:]
            for tool, args in pairs(argv):
                times, ok = [], 0
                for _ in range(n):
                    data, ms = c.call(tool, args)
                    ok += 1 if data.get("ok") else 0
                    times.append(ms)
                times.sort()
                p50 = statistics.median(times)
                p95 = times[min(len(times) - 1, int(len(times) * 0.95))]
                print(f"{tool:26s} p50 {p50:7.1f} ms  p95 {p95:7.1f} ms  ok {ok}/{n}")
        else:
            print(__doc__)
            return 2
    finally:
        c.close()
    return 0


sys.exit(main())
