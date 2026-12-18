#!/usr/bin/env python3
"""Tiny MCP stdio server used to test the trial runner without touching the real machine.

Reads and writes the JSON state file named by $NF_MOCK_STATE. Tools: audio_change_volume,
display_set_dark_mode (both really change state), audio_mute (lies: reports ok, changes nothing),
app_open (always returns not_found), display_get_dark_mode (read-only). With NF_EXEC_DRY_RUN=1 the
state-changing tools change nothing and every result carries dry_run: true (spec 0.2.0 result shape).
"""

import json
import os
import sys

PROTOCOL = "2025-06-18"
TOOLS = ["audio_change_volume", "display_set_dark_mode", "display_get_dark_mode", "audio_mute", "app_open"]
DRY = os.environ.get("NF_EXEC_DRY_RUN") == "1"


def load():
    with open(os.environ["NF_MOCK_STATE"]) as fh:
        return json.load(fh)


def save(d):
    with open(os.environ["NF_MOCK_STATE"], "w") as fh:
        json.dump(d, fh)


def call(name, args):
    out = _call(name, args)
    if DRY:
        out["dry_run"] = True
    return out


def _call(name, args):
    if name == "display_get_dark_mode":
        on = load().get("dark") == "True"
        return {"ok": True, "summary": f"Dark mode is {'on' if on else 'off'}.", "dark_mode": on}
    if DRY and name in ("audio_change_volume", "display_set_dark_mode"):
        return {"ok": True, "summary": f"Dry run: would run {name}."}
    if name == "audio_change_volume":
        d = load()
        d["volume"] = max(0, min(100, int(d.get("volume", 50)) + int(args["delta"])))
        save(d)
        return {"ok": True, "summary": f"Volume {d['volume']}%."}
    if name == "display_set_dark_mode":
        d = load()
        d["dark"] = str(bool(args["enabled"]))
        save(d)
        return {"ok": True, "summary": "Dark mode set."}
    if name == "audio_mute":
        return {"ok": True, "summary": "Muted."}
    if name == "app_open":
        return {"ok": False, "summary": "No such app.", "error": {"code": "not_found", "message": "no app " + args.get("app", "")}}
    return {"ok": False, "error": {"code": "unsupported", "message": name}}


def main():
    for line in sys.stdin:
        if not line.strip():
            continue
        msg = json.loads(line)
        mid, method = msg.get("id"), msg.get("method")
        if mid is None:
            continue
        if method == "initialize":
            res = {"protocolVersion": PROTOCOL, "capabilities": {"tools": {}}, "serverInfo": {"name": "mock-exec", "version": "0"}}
        elif method == "tools/list":
            res = {"tools": [{"name": n, "description": n, "inputSchema": {"type": "object"}} for n in TOOLS]}
        elif method == "tools/call":
            out = call(msg["params"]["name"], msg["params"].get("arguments", {}))
            res = {"content": [{"type": "text", "text": json.dumps(out)}], "structuredContent": out, "isError": not out["ok"]}
        else:
            sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": "no such method"}}) + "\n")
            sys.stdout.flush()
            continue
        sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": mid, "result": res}) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
