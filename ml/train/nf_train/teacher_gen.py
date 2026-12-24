"""Teacher data for the planner A/B test (arm B): an open-weight teacher (LoyalAI/loyal-6gb, Apache-2.0) writes varied, natural spoken
requests together with the gold tool calls for our 52 tools. Nothing here calls a paid API: the endpoint must be a local
llama-server (patched llama.cpp, see infra/aws/jobs/teacher.sh in the branch archive/experiments-20261223).

    python -m nf_train.teacher_gen --base-url http://127.0.0.1:8080/v1 --model loyal --target 6000 \
        --exclude ~/nightfoll-data/datasets/ab/sealed_test.jsonl ~/nightfoll-data/datasets/ab/heldout_phrasing.jsonl \
        --out ~/nightfoll-data/datasets/planner/teacher.jsonl

The teacher never sees any eval row. Filters, in order: JSON parse, every call valid against spec/tools.json, render -> parse round trip
equals the gold calls, spoken slots present in the utterance, no duplicate utterance or target signature, and no near duplicate of an
eval row (exact normalized hash, or 70 percent of its word trigrams shared, or word-set Jaccard above 0.8).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import random
import re
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from typing import Any, Callable, Iterable

from .common import assert_open_endpoint, read_jsonl, write_jsonl
from .data_plan import norm_utterance, utterance_hash
from .nf_commands import MAC_APPS, WIN_APPS, COMMON_APPS, make_context
from .paraphrase import slots_preserved
from .toolcalls import ToolCall, calls_equal, openai_tools, parse_tool_calls, render_tool_calls, tool_index, validate_call

STYLES = ["short and blunt, like talking to a voice assistant", "polite and complete sentences", "casual with filler words (um, like, so)",
          "Indian English phrasing", "slightly mis-transcribed by speech recognition (homophones, missing words)", "rambling, with the request at the end",
          "very terse, two to four words", "indirect, describing the goal rather than the command", "numbers spoken as words"]
KINDS = [("calls", 0.80), ("clarify", 0.12), ("no_tool", 0.08)]

# Static prefix first (identical in every request, so llama-server reuses its KV cache), the varying part last.
PREFIX = """You write training data for a voice assistant that controls a computer. Below are the tools it can call.

{tools}

Rules: use only the listed tools and only their listed arguments. Use ONLY tool names and argument values that follow from what the person
said. The person does not say tool names. Never write the same sentence twice. Answer with a JSON array only. Each item is
{{"utterance": "...", "kind": "calls", "calls": [{{"name": "...", "arguments": {{...}}}}]}}
or {{"utterance": "...", "kind": "clarify", "reply": "a short question that resolves the ambiguity"}}
or {{"utterance": "...", "kind": "no_tool", "reply": "a short helpful answer, no action"}}.

"""
TASK = """Write {k} different things a real person might say out loud to the assistant on a {platform} computer, each with the exact
tool calls that carry it out. Style for this batch: {style}. Focus on these tools, but vary the apps, files, numbers and wording: {focus}.
{extra}"""


def tool_digest(tools: list[dict[str, Any]]) -> str:
    lines = []
    for t in tools:
        fn = t["function"]
        props = fn["parameters"].get("properties", {})
        req = set(fn["parameters"].get("required", []))
        args = ", ".join(f"{k}{'*' if k in req else ''}:{v.get('type', 'string')}" + (f"{v['enum']}" if v.get("enum") else "") for k, v in props.items())
        lines.append(f"- {fn['name']}({args}): {fn.get('description', '')[:110]}")
    return "\n".join(lines)


def build_request(rng: random.Random, tools: list[dict[str, Any]], k: int = 5) -> tuple[str, str]:
    platform = rng.choice(["macOS", "Windows"])
    focus = rng.sample([t["function"]["name"] for t in tools], 4)
    kind = rng.choices([x for x, _ in KINDS], [w for _, w in KINDS])[0]
    extra = {"calls": "Most items should be calls; two of the items may need two or three calls in order.",
             "clarify": "Make every item a request that is too vague or missing something essential, so the assistant must ask a question.",
             "no_tool": "Make every item a question or remark that needs no computer action."}[kind]
    apps = rng.sample(MAC_APPS + WIN_APPS + COMMON_APPS, 6)
    prompt = PREFIX.format(tools=tool_digest(tools)) + TASK.format(platform=platform, k=k, style=rng.choice(STYLES), focus=", ".join(focus),
                                                                   extra=extra + f" Apps you may use: {', '.join(apps)}, and others.")
    return prompt, platform.lower()


def chat(base_url: str, model: str, prompt: str, temperature: float = 1.0, timeout: float = 300) -> str:
    assert_open_endpoint(base_url)
    if not re.match(r"^https?://(127\.0\.0\.1|localhost)(:\d+)?/", base_url + "/"):
        raise RuntimeError("the teacher must run locally (llama-server on the job host), got " + base_url)
    body = {"model": model, "messages": [{"role": "user", "content": prompt}], "temperature": temperature, "top_p": 0.95, "top_k": 20,
            "presence_penalty": 0.5, "max_tokens": 1200, "cache_prompt": True, "chat_template_kwargs": {"enable_thinking": False}}
    req = urllib.request.Request(base_url.rstrip("/") + "/chat/completions", data=json.dumps(body).encode(), headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read())["choices"][0]["message"]["content"] or ""


# ------------------------------------------------------------------ filtering
def _trigrams(s: str) -> set[tuple[str, str, str]]:
    w = norm_utterance(s).split()
    return {tuple(w[i : i + 3]) for i in range(len(w) - 2)}


class EvalIndex:
    """Exact-hash and n-gram near-duplicate check against eval utterances (kept only as hashes and trigram sets in memory)."""

    def __init__(self, utterances: Iterable[str]):
        self.hashes: set[str] = set()
        self.tri: list[set] = []
        self.words: list[set] = []
        self.inv: dict[Any, list[int]] = {}
        for u in utterances:
            self.hashes.add(utterance_hash(u))
            i = len(self.tri)
            t = _trigrams(u)
            self.tri.append(t)
            self.words.append(set(norm_utterance(u).split()))
            for g in t:
                self.inv.setdefault(g, []).append(i)

    def near(self, utt: str, tri_thresh: float = 0.7, jac_thresh: float = 0.8) -> bool:
        if utterance_hash(utt) in self.hashes:
            return True
        t = _trigrams(utt)
        w = set(norm_utterance(utt).split())
        cand: dict[int, int] = {}
        for g in t:
            for i in self.inv.get(g, ()):
                cand[i] = cand.get(i, 0) + 1
        for i, c in cand.items():
            if self.tri[i] and c / len(self.tri[i]) >= tri_thresh:
                return True
        if len(w) >= 3:  # short utterances: word-set Jaccard against every eval row sharing a word
            for ew in self.words:
                if len(ew) >= 3 and len(w & ew) / len(w | ew) >= jac_thresh:
                    return True
        return False


def check_item(item: Any, platform: str, idx: dict[str, dict], ev: EvalIndex | None) -> tuple[dict[str, Any] | None, str]:
    """Return (unified planner row or None, reject reason)."""
    if not isinstance(item, dict) or not isinstance(item.get("utterance"), str):
        return None, "shape"
    utt = item["utterance"].strip()
    if not 2 < len(utt) < 240:
        return None, "length"
    kind = item.get("kind")
    if kind == "calls":
        raw = item.get("calls")
        if not isinstance(raw, list) or not raw or len(raw) > 4:
            return None, "calls_shape"
        try:
            calls = [ToolCall(c["name"], dict(c.get("arguments", {}))) for c in raw]
        except (KeyError, TypeError, ValueError):
            return None, "calls_shape"
        if any(validate_call(c, idx) for c in calls):
            return None, "invalid_call"
        if not calls_equal(parse_tool_calls(render_tool_calls(calls)), calls, idx):
            return None, "roundtrip"
        gold = [{"name": c.name, "arguments": c.arguments} for c in calls]
        if not slots_preserved(utt, gold):
            return None, "slots_not_spoken"
        target = {"kind": "calls", "calls": gold}
    elif kind in ("clarify", "no_tool"):
        reply = item.get("reply")
        if not isinstance(reply, str) or not reply.strip():
            return None, "no_reply"
        if kind == "clarify" and "?" not in reply:
            return None, "clarify_without_question"
        target = {"kind": kind, "text": reply.strip()}
    else:
        return None, "kind"
    if ev is not None and ev.near(utt):
        return None, "near_eval"
    domain = target["calls"][0]["name"].split("_")[0] if kind == "calls" else kind
    rid = "teach-" + hashlib.sha256((utt + json.dumps(target, sort_keys=True)).encode()).hexdigest()[:12]
    ctx = make_context(random.Random(rid), "macos" if platform == "macos" else "windows")
    return {"id": rid, "source": "teacher-loyal6gb", "category": domain, "platform": platform, "context": ctx,
            "messages": [{"role": "user", "content": utt}], "tools": "nightfoll", "target": target, "split": "train"}, ""


def parse_items(text: str) -> list[Any]:
    text = re.sub(r"<think>.*?</think>", "", text, flags=re.S)
    m = re.search(r"\[.*\]", text, re.S)
    if not m:
        return []
    try:
        out = json.loads(m.group(0))
    except json.JSONDecodeError:
        return []
    return out if isinstance(out, list) else []


def generate(ask: Callable[[str], str], target: int, seed: int = 0, k: int = 5, workers: int = 16, exclude_utts: Iterable[str] = (),
             max_requests: int | None = None, stats: dict[str, int] | None = None) -> list[dict[str, Any]]:
    """Run requests until `target` rows pass the filters (or max_requests). `ask(prompt) -> text` is injected so tests need no server."""
    rng = random.Random(seed)
    tools = openai_tools()
    idx = tool_index()
    ev = EvalIndex(exclude_utts) if exclude_utts else None
    stats = stats if stats is not None else {}
    rows: list[dict[str, Any]] = []
    seen_utt: set[str] = set()
    seen_sig: set[str] = set()
    max_requests = max_requests or int(target / 2 + 50)
    batch = workers * 2
    done = 0
    with ThreadPoolExecutor(workers) as pool:
        while len(rows) < target and done < max_requests:
            reqs = [build_request(rng, tools, k) for _ in range(min(batch, max_requests - done))]
            done += len(reqs)
            for (prompt, platform), text in zip(reqs, pool.map(lambda r: _safe(ask, r[0]), reqs)):
                for item in parse_items(text):
                    row, why = check_item(item, platform, idx, ev)
                    if row is None:
                        stats[why] = stats.get(why, 0) + 1
                        continue
                    u = norm_utterance(row["messages"][0]["content"])
                    sig = u + json.dumps(row["target"], sort_keys=True)
                    if u in seen_utt or sig in seen_sig:
                        stats["duplicate"] = stats.get("duplicate", 0) + 1
                        continue
                    seen_utt.add(u)
                    seen_sig.add(sig)
                    rows.append(row)
                    stats["kept"] = stats.get("kept", 0) + 1
    stats["requests"] = done
    return rows[:target]


def _safe(ask: Callable[[str], str], prompt: str) -> str:
    try:
        return ask(prompt)
    except Exception:  # server hiccup: count as an empty answer, the loop issues more requests
        return ""


def main(argv=None) -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--base-url", default="http://127.0.0.1:8080/v1")
    ap.add_argument("--model", default="loyal")
    ap.add_argument("--target", type=int, default=6000)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--workers", type=int, default=16)
    ap.add_argument("--max-requests", type=int, default=0)
    ap.add_argument("--exclude", nargs="*", default=[], help="eval JSONL files (planner rows); only used for the near-duplicate filter")
    ap.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    ex = [r["messages"][-1]["content"] for p in a.exclude for r in read_jsonl(os.path.expanduser(p))]
    stats: dict[str, int] = {}
    rows = generate(lambda p: chat(a.base_url, a.model, p), a.target, a.seed, workers=a.workers, exclude_utts=ex, max_requests=a.max_requests or None, stats=stats)
    n = write_jsonl(os.path.expanduser(a.out), rows)
    print(json.dumps({"rows": n, **stats, "excluded_eval_rows": len(ex)}))


if __name__ == "__main__":
    main()
