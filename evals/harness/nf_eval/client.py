"""OpenAI-compatible chat client with tool calling."""

import json
import re
import time

import httpx

TOOL_TAG = re.compile(r"<tool_call>\s*(\{.*?\})\s*</tool_call>", re.S)


class Endpoint:
    def __init__(self, base_url, model, api_key="none", chat_template_kwargs=None, extra_body=None,
                 temperature=0.0, max_tokens=512, timeout=120.0):
        self.base = base_url.rstrip("/")
        self.model = model
        self.chat_template_kwargs = chat_template_kwargs
        self.extra_body = extra_body or {}
        self.temperature = temperature
        self.max_tokens = max_tokens
        self.client = httpx.Client(timeout=timeout, headers={"Authorization": f"Bearer {api_key}"})

    def chat(self, messages, tools, retries=2):
        body = {"model": self.model, "messages": messages, "tools": tools, "tool_choice": "auto",
                "temperature": self.temperature, "max_tokens": self.max_tokens, "stream": False}
        if self.chat_template_kwargs is not None:
            body["chat_template_kwargs"] = self.chat_template_kwargs
        body.update(self.extra_body)
        url = self.base + "/chat/completions"
        last = None
        for attempt in range(retries + 1):
            t0 = time.perf_counter()
            try:
                r = self.client.post(url, json=body)
                dt = time.perf_counter() - t0
                if r.status_code >= 500 and attempt < retries:
                    last = f"http {r.status_code}"
                    time.sleep(1 + attempt)
                    continue
                r.raise_for_status()
                return r.json(), dt, None
            except (httpx.HTTPError, ValueError) as e:
                last = f"{type(e).__name__}: {e}"
                if attempt < retries:
                    time.sleep(1 + attempt)
        return None, 0.0, last

    def close(self):
        self.client.close()


def parse_message(resp):
    """Return (calls, invalid_json, content, completion_tokens)."""
    msg = resp["choices"][0]["message"]
    content = msg.get("content") or ""
    calls, bad = [], False
    for tc in msg.get("tool_calls") or []:
        fn = tc.get("function", {})
        raw = fn.get("arguments", "")
        if isinstance(raw, dict):
            args = raw
        else:
            try:
                args = json.loads(raw) if raw and raw.strip() else {}
                if not isinstance(args, dict):
                    raise ValueError("arguments not an object")
            except ValueError:
                bad = True
                args = {}
        calls.append({"tool": fn.get("name", ""), "args": args})
    if not calls:
        for m in TOOL_TAG.finditer(content):
            try:
                d = json.loads(m.group(1))
                a = d.get("arguments", {})
                calls.append({"tool": d.get("name", ""), "args": json.loads(a) if isinstance(a, str) else a})
            except ValueError:
                bad = True
    toks = (resp.get("usage") or {}).get("completion_tokens")
    return calls, bad, content, toks
