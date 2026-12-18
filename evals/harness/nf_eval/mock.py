"""Mock OpenAI-compatible server for harness tests.

Modes:
  oracle   returns the expected plan for each known suite text (needs the suite)
  noisy    like oracle but corrupts a deterministic share of answers (wrong arg, wrong tool, no call, bad JSON)
  garbage  returns malformed tool arguments
"""

import hashlib
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from .spec import load_suite


def make_server(mode="oracle", error_rate=0.2, suite=None, port=0, delay=0.0):
    suite = suite if suite is not None else load_suite()
    by_text = {r["text"]: r for r in suite}

    def corrupt(row, i):
        calls = [dict(c, args=dict(c["args"])) for c in row["calls"]]
        kind = i % 4
        if kind == 0 and calls and calls[0]["args"]:
            k = sorted(calls[0]["args"])[0]
            v = calls[0]["args"][k]
            calls[0]["args"][k] = (v + 1) if isinstance(v, int) and not isinstance(v, bool) else (not v if isinstance(v, bool) else str(v) + " x")
            return calls, False
        if kind == 1:
            return [{"tool": "app_list_running", "args": {}}], False
        if kind == 2:
            return [], False
        return calls, True

    class H(BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_POST(self):
            n = int(self.headers.get("Content-Length", 0))
            body = json.loads(self.rfile.read(n))
            text = body["messages"][-1]["content"]
            row = by_text.get(text)
            calls = row["calls"] if row else []
            bad = False
            if mode == "garbage":
                bad = True
            elif mode == "noisy" and row:
                h = int(hashlib.sha256(text.encode()).hexdigest(), 16)
                if (h % 1000) / 1000 < error_rate:
                    calls, bad = corrupt(row, h // 1000)
            if delay:
                import time
                time.sleep(delay)
            tcs = []
            for i, c in enumerate(calls):
                args = json.dumps(c["args"]) if not (bad and i == 0) else '{"broken": '
                tcs.append({"id": f"call_{i}", "type": "function", "function": {"name": c["tool"], "arguments": args}})
            msg = {"role": "assistant", "content": "" if tcs else "Which one do you mean?"}
            if tcs:
                msg["tool_calls"] = tcs
            out = {"id": "mock", "object": "chat.completion", "model": body.get("model", "mock"),
                   "choices": [{"index": 0, "message": msg, "finish_reason": "tool_calls" if tcs else "stop"}],
                   "usage": {"prompt_tokens": 100, "completion_tokens": 10 * len(tcs) or 8}}
            data = json.dumps(out).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    srv = ThreadingHTTPServer(("127.0.0.1", port), H)
    return srv


def serve_in_thread(**kw):
    srv = make_server(**kw)
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    return srv, f"http://127.0.0.1:{srv.server_address[1]}/v1"
