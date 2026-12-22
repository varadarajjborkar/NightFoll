#!/usr/bin/env python3
"""Host-side MCP client for the executor inside a test VM (stdio over ssh).

  nfx.py <vm> call TOOL '{"arg": 1}' [TOOL '{"arg": 2}' ...]   prints one JSON object per call
  nfx.py <vm> state OUT.json                                   app list, window list, front AX tree

The executor runs in the guest's GUI session through `gui` (see guest-setup.sh), so it sees the guest
desktop, never the host's. Standard library only.
"""
import json
import os
import subprocess
import sys

HOME = os.path.expanduser("~")
KEY = os.environ.get("NF_VM_KEY", f"{HOME}/nightfoll-data/vm/ssh/nf_vm_ed25519")
VMCTL = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "vmctl.sh")
GUEST_EXEC = os.environ.get("NF_GUEST_EXEC", "/Users/lume/nf/bin/nf-exec-mac")
GUEST_GUI = os.environ.get("NF_GUEST_GUI", "/Users/lume/nf/gui")


class Client:
    def __init__(self, vm):
        ip = subprocess.run([VMCTL, "ip", vm], capture_output=True, text=True, check=True).stdout.strip()
        cmd = ["ssh", "-i", KEY, "-o", "IdentitiesOnly=yes", "-o", "StrictHostKeyChecking=no",
               "-o", "UserKnownHostsFile=/dev/null", "-o", "LogLevel=ERROR", "-o", "BatchMode=yes",
               f"lume@{ip}", f"{GUEST_GUI} {GUEST_EXEC}"]
        self.p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, text=True, bufsize=1)
        self.n = 1
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                "clientInfo": {"name": "nf-testbed", "version": "0"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, msg):
        self.p.stdin.write(json.dumps(msg) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        i = self.n
        self.n += 1
        self.send({"jsonrpc": "2.0", "id": i, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise RuntimeError("executor closed stdout")
            try:
                msg = json.loads(line)
            except ValueError:
                continue
            if msg.get("id") == i:
                return msg

    def call(self, tool, args):
        r = self.rpc("tools/call", {"name": tool, "arguments": args})
        if "error" in r:
            return {"ok": False, "rpc_error": r["error"]}
        res = r["result"]
        return res.get("structuredContent") or json.loads(res["content"][0]["text"])

    def close(self):
        try:
            self.p.stdin.close()
            self.p.wait(timeout=5)
        except Exception:
            self.p.kill()


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    vm, cmd, rest = sys.argv[1], sys.argv[2], sys.argv[3:]
    c = Client(vm)
    try:
        if cmd == "call":
            for i in range(0, len(rest), 2):
                args = json.loads(rest[i + 1]) if i + 1 < len(rest) else {}
                print(json.dumps({"tool": rest[i], "result": c.call(rest[i], args)}))
        elif cmd == "state":
            out = {"apps": c.call("app_list_running", {}), "windows": c.call("window_list", {}),
                   "tree": c.call("ui_tree", {})}
            with open(rest[0], "w") as f:
                json.dump(out, f, indent=1)
        else:
            print(__doc__)
            return 2
    finally:
        c.close()
    return 0


sys.exit(main())
