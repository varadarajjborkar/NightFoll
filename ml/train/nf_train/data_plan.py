"""Planner data: unified rows, open tool-calling set converters, mixing, exclusion, rendering.

Unified planner row:

    {"id": str, "source": str, "platform": "macos|windows|generic", "context": {...},
     "messages": [{"role": "user|assistant|tool", "content": str}, ...]   # history ends on a user or tool turn
     "tools": "nightfoll" | [OpenAI function dicts],
     "target": {"kind": "calls", "calls": [{"name", "arguments"}]} | {"kind": "clarify|no_tool", "text": str},
     "split": "train|val"}

The assistant completion for SFT is the rendered tool calls (Qwen XML form) or the text reply.
Open-set labels were made by their authors (several with closed models long ago); we call no paid
API. Hold-out data of the evals workstream is only ever read as hashes, to exclude it.
"""

from __future__ import annotations

import ast
import hashlib
import json
import random
import re
import subprocess
from typing import Any, Iterable

from .common import read_jsonl
from .prompts import planner_system
from .toolcalls import ToolCall, android_tools, openai_tools, parse_tool_calls, render_tool_calls

MAX_TOOL_TEXT = 600  # chars kept from tool responses in converted open data


# ------------------------------------------------------------------ exclusion of the sealed eval split

def norm_utterance(s: str) -> str:
    return re.sub(r"[^a-z0-9]+", " ", s.casefold()).strip()


def utterance_hash(s: str) -> str:
    return hashlib.sha256(norm_utterance(s).encode()).hexdigest()


def exclusion_hashes_from_git(ref: str = "origin/ws/evals", repo: str = ".") -> set[str]:
    """Hashes of every utterance in the evals workstream's test files. Content is never stored or written.

    Run `git fetch origin ws/evals` first. Looks at JSON or JSONL files whose path contains 'test' under
    evals/; takes any of the string fields utterance, transcript, text, input, query, prompt, command.
    """
    out: set[str] = set()
    try:
        files = subprocess.run(["git", "-C", repo, "ls-tree", "-r", "--name-only", ref], capture_output=True, text=True, check=True).stdout.split()
    except subprocess.CalledProcessError:
        return out
    keys = ("utterance", "transcript", "text", "input", "query", "prompt", "command")
    for f in files:
        suite = f.startswith("evals/") and f.rsplit("/", 1)[-1].startswith("suite") and f.endswith(".jsonl")
        if not f.startswith("evals/") or not (suite or "test" in f.lower()) or not f.endswith((".json", ".jsonl")):
            continue
        blob = subprocess.run(["git", "-C", repo, "show", f"{ref}:{f}"], capture_output=True, text=True).stdout
        rows: list[Any] = []
        try:
            rows = json.loads(blob) if f.endswith(".json") else [json.loads(l) for l in blob.splitlines() if l.strip()]
        except json.JSONDecodeError:
            continue
        if isinstance(rows, dict):
            rows = rows.get("cases") or rows.get("tasks") or list(rows.values())
        for r in rows if isinstance(rows, list) else []:
            if isinstance(r, dict):
                if suite and r.get("split") != "test":
                    continue  # only the sealed split is excluded; the dev rows stay usable for tuning
                for k in keys:
                    if isinstance(r.get(k), str):
                        out.add(utterance_hash(r[k]))
    return out


def exclusion_hashes(git_ref: str | None = None, hashes_file: str | None = None) -> set[str]:
    """Sealed-eval utterance hashes from a git ref (Mac) and/or a text file with one hash per line (GPU hosts have no git checkout).

    Fails loudly if a source was asked for and yielded nothing: a silent empty set would train on the sealed test.
    """
    out: set[str] = set()
    if git_ref:
        out |= exclusion_hashes_from_git(git_ref)
    if hashes_file:
        import os

        with open(os.path.expanduser(hashes_file)) as f:
            out |= {line.strip() for line in f if line.strip()}
    if (git_ref or hashes_file) and not out:
        raise RuntimeError(f"exclusion requested (git_ref={git_ref!r}, hashes_file={hashes_file!r}) but no hashes were found; refusing to train")
    return out


def drop_excluded(rows: Iterable[dict[str, Any]], hashes: set[str]) -> tuple[list[dict[str, Any]], int]:
    kept, dropped = [], 0
    for r in rows:
        last_user = next((m["content"] for m in reversed(r["messages"]) if m["role"] == "user"), "")
        if hashes and utterance_hash(last_user) in hashes:
            dropped += 1
            continue
        kept.append(r)
    return kept, dropped


# ------------------------------------------------------------------ open dataset converters

_TYPE_FIX = {"dict": "object", "str": "string", "int": "integer", "float": "number", "bool": "boolean", "list": "array",
             "tuple": "array", "any": "string"}


def _fix_schema(node: Any) -> Any:
    if isinstance(node, dict):
        out = {}
        for k, v in node.items():
            if k == "type" and isinstance(v, str):
                out[k] = _TYPE_FIX.get(v.lower(), v.lower())
            elif k == "default":
                continue
            else:
                out[k] = _fix_schema(v)
        return out
    if isinstance(node, list):
        return [_fix_schema(x) for x in node]
    return node


def _as_tool(fn: dict[str, Any]) -> dict[str, Any]:
    params = _fix_schema(fn.get("parameters") or {"type": "object", "properties": {}})
    if params.get("type") != "object":
        params["type"] = "object"
    req = fn.get("required")
    if isinstance(req, list) and "required" not in params:
        params["required"] = req
    return {"type": "function", "function": {"name": fn["name"], "description": fn.get("description", ""), "parameters": params}}


def _split_top(s: str) -> list[str]:
    """Split a python-style call list body on top-level commas."""
    out, depth, cur, q = [], 0, [], None
    for ch in s:
        if q:
            cur.append(ch)
            if ch == q:
                q = None
            continue
        if ch in "\"'":
            q = ch
            cur.append(ch)
        elif ch in "([{":
            depth += 1
            cur.append(ch)
        elif ch in ")]}":
            depth -= 1
            cur.append(ch)
        elif ch == "," and depth == 0:
            out.append("".join(cur).strip())
            cur = []
        else:
            cur.append(ch)
    if "".join(cur).strip():
        out.append("".join(cur).strip())
    return out


def parse_pycalls(text: str) -> list[ToolCall] | None:
    """Parse `[Name(a=1, b="x"), Other()]` (ToolACE / When2Call style). Names may contain spaces. None if not a call list."""
    t = text.strip()
    if t.startswith("<TOOLCALL>"):
        t = re.sub(r"</?TOOLCALL>", "", t).strip()
    if not (t.startswith("[") and t.endswith("]")):
        return None
    inner = t[1:-1].strip()
    if not inner:
        return None
    calls: list[ToolCall] = []
    for part in _split_top(inner):
        m = re.match(r"^([^()]+)\((.*)\)$", part, re.S)
        if not m:
            return None
        name, argstr = m.group(1).strip(), m.group(2).strip()
        args: dict[str, Any] = {}
        if argstr:
            try:
                node = ast.parse(f"f({argstr})", mode="eval").body
                for kw in node.keywords:  # type: ignore[attr-defined]
                    args[kw.arg] = ast.literal_eval(kw.value)
            except (SyntaxError, ValueError):
                return None
        calls.append(ToolCall(name, args))
    return calls


def _trunc(s: str) -> str:
    return s if len(s) <= MAX_TOOL_TEXT else s[:MAX_TOOL_TEXT] + " ...[truncated]"


def _target_from_text(text: str) -> dict[str, Any] | None:
    calls = parse_pycalls(text) or parse_tool_calls(text)
    if calls:
        return {"kind": "calls", "calls": [{"name": c.name, "arguments": c.arguments} for c in calls]}
    text = text.strip()
    if not text:
        return None
    if "?" in text and len(text) < 400:
        return {"kind": "clarify", "text": text}
    return {"kind": "no_tool", "text": text}


def convert_toolace(row: dict[str, Any], idx: int) -> list[dict[str, Any]]:
    sysmsg = row["system"]
    start = sysmsg.find("invoke:")
    if start < 0:
        return []
    try:
        funcs, _ = json.JSONDecoder().raw_decode(sysmsg[start + len("invoke:"):].lstrip())
        tools = [_as_tool(f) for f in funcs]
    except (json.JSONDecodeError, KeyError, TypeError):
        return []
    hist: list[dict[str, str]] = []
    out = []
    for turn in row["conversations"]:
        role = {"user": "user", "assistant": "assistant", "tool": "tool"}.get(turn["from"])
        if role is None:
            return out
        if role == "assistant" and hist and hist[-1]["role"] in ("user", "tool"):
            tgt = _target_from_text(turn["value"])
            if tgt and tgt["kind"] != "calls" and hist[-1]["role"] == "tool":
                tgt = None  # a summary of tool output is not a planning decision
            if tgt and len(out) < 2 and len(hist) <= 5:
                out.append({"id": f"toolace-{idx}-{len(out)}", "source": "toolace", "platform": "generic", "context": {},
                            "messages": list(hist), "tools": tools, "target": tgt})
        hist.append({"role": role, "content": _trunc(turn["value"]) if role == "tool" else turn["value"]})
    return out


def convert_hermes(row: dict[str, Any], idx: int) -> list[dict[str, Any]]:
    try:
        tools_raw = row["tools"] if isinstance(row.get("tools"), list) else json.loads(row["tools"])
        tools = [_as_tool(t["function"] if "function" in t else t) for t in tools_raw]
    except (json.JSONDecodeError, KeyError, TypeError):
        return []
    conv = row["conversations"]
    users = [c for c in conv if c["from"] == "human"]
    gpts = [c for c in conv if c["from"] == "gpt"]
    if not users or not gpts:
        return []
    calls = parse_tool_calls(gpts[0]["value"])
    if not calls:
        return []
    return [{"id": f"hermes-{row.get('id', idx)}", "source": "hermes", "platform": "generic", "context": {},
             "messages": [{"role": "user", "content": users[0]["value"]}], "tools": tools,
             "target": {"kind": "calls", "calls": [{"name": c.name, "arguments": c.arguments} for c in calls]}}]


def convert_when2call(row: dict[str, Any], idx: int) -> list[dict[str, Any]]:
    try:
        tools = []
        for t in row["tools"]:
            fn = json.loads(t) if isinstance(t, str) else t
            tools.append(_as_tool(fn))
    except (json.JSONDecodeError, KeyError):
        return []
    msgs = row["messages"]
    if len(msgs) < 2 or msgs[0]["role"] != "user" or msgs[-1]["role"] != "assistant":
        return []
    last = msgs[-1]
    if last.get("tool_calls"):
        calls = []
        for tc in last["tool_calls"]:
            fn = tc.get("function", tc)
            a = fn.get("arguments", {})
            calls.append(ToolCall(fn["name"], json.loads(a) if isinstance(a, str) else a))
        tgt = {"kind": "calls", "calls": [{"name": c.name, "arguments": c.arguments} for c in calls]}
    else:
        tgt = _target_from_text(last.get("content") or "")
    if not tgt:
        return []
    return [{"id": f"when2call-{idx}", "source": "when2call", "platform": "generic", "context": {},
             "messages": [{"role": "user", "content": msgs[0]["content"]}], "tools": tools, "target": tgt}]


def convert_glaive(row: dict[str, Any], idx: int) -> list[dict[str, Any]]:
    sysmsg = row["system"]
    tools = []
    for m in re.finditer(r"\{\s*\"name\".*?\n\}", sysmsg, re.S):
        try:
            tools.append(_as_tool(json.loads(m.group(0))))
        except (json.JSONDecodeError, KeyError):
            continue
    chat = row["chat"]
    parts = re.split(r"\n\n\n(?=USER:|ASSISTANT:|FUNCTION RESPONSE:)", chat)
    hist: list[dict[str, str]] = []
    out = []
    for p in parts:
        p = p.replace("<|endoftext|>", "").strip()
        if p.startswith("USER:"):
            hist.append({"role": "user", "content": p[5:].strip()})
        elif p.startswith("FUNCTION RESPONSE:"):
            hist.append({"role": "tool", "content": _trunc(p[18:].strip())})
        elif p.startswith("ASSISTANT:"):
            body = p[10:].strip()
            m = re.match(r"<functioncall>\s*(\{.*\})\s*$", body, re.S)
            if m:
                nm = re.search(r'"name":\s*"([^"]+)"', m.group(1))
                am = re.search(r'"arguments":\s*\'(.*)\'\s*\}\s*$', m.group(1), re.S)
                try:
                    args = json.loads(am.group(1)) if am else {}
                except json.JSONDecodeError:
                    break
                tgt = {"kind": "calls", "calls": [{"name": nm.group(1), "arguments": args}]} if nm else None
                rendered = render_tool_calls([ToolCall(nm.group(1), args)]) if nm else body
            else:
                tgt = _target_from_text(body)
                rendered = body
            if tgt and tgt["kind"] != "calls" and hist and hist[-1]["role"] == "tool":
                tgt = None
            if tgt and hist and hist[-1]["role"] in ("user", "tool") and len(out) < 2 and tools:
                out.append({"id": f"glaive-{idx}-{len(out)}", "source": "glaive", "platform": "generic", "context": {},
                            "messages": list(hist), "tools": tools, "target": tgt})
            hist.append({"role": "assistant", "content": rendered})
    return out


CONVERTERS = {"toolace": convert_toolace, "hermes": convert_hermes, "when2call": convert_when2call, "glaive": convert_glaive}


# ------------------------------------------------------------------ rendering

def tool_platform(row: dict[str, Any]) -> str | None:
    """Platform that filters the tool catalogue: macos and windows use spec/tools.json as before, android uses the 0.4.0 draft (19 tools); anything else gets the full list."""
    return row.get("platform") if row.get("platform") in ("macos", "windows", "android") else None


def pick_tools(row: dict[str, Any], rng: random.Random, full_prob: float = 0.5, platform: str | None = None,
               distractors: tuple[int, int] = (6, 22)) -> list[dict[str, Any]]:
    """Tool list for a row. NightFoll rows use the full catalogue with probability full_prob, else gold tools plus lo..hi distractors."""
    if row["tools"] != "nightfoll":
        return row["tools"]
    allt = android_tools() if platform == "android" else openai_tools(platform=platform)
    if rng.random() < full_prob:
        return allt
    gold = {c["name"] for c in row["target"].get("calls", [])}
    for m in row["messages"]:
        for c in parse_tool_calls(m["content"]) if m["role"] == "assistant" else []:
            gold.add(c.name)
    pool = [t for t in allt if t["function"]["name"] not in gold]
    k = rng.randint(distractors[0], distractors[1])
    chosen = [t for t in allt if t["function"]["name"] in gold] + rng.sample(pool, min(k, len(pool)))
    rng.shuffle(chosen)
    return chosen


def assistant_text(target: dict[str, Any]) -> str:
    if target["kind"] == "calls":
        return render_tool_calls(target["calls"])
    return target.get("text", "")


def build_messages(row: dict[str, Any]) -> list[dict[str, Any]]:
    if row.get("system"):  # rows of the planner v3 sources carry the exact production system text (ml/data/planner_v3)
        return [{"role": "system", "content": row["system"]}] + [{"role": m["role"], "content": m["content"]} for m in row["messages"]]
    sys_text = planner_system(row.get("platform", "generic"), row.get("context") or {}) if row["source"].startswith("nightfoll") else \
        "You are a helpful assistant. Call a function only when it fits the request and all required details are given; otherwise ask or answer in text."
    return [{"role": "system", "content": sys_text}] + [{"role": m["role"], "content": m["content"]} for m in row["messages"]]


def render_sft(tokenizer, row: dict[str, Any], rng: random.Random, full_prob: float = 0.5, enable_thinking: bool = False,
               distractors: tuple[int, int] = (6, 22)) -> tuple[str, str]:
    """(prompt_text, completion_text). The prompt ends with the generation prefix; completion ends with <|im_end|>."""
    tools = pick_tools(row, rng, full_prob, tool_platform(row), distractors)
    prompt = tokenizer.apply_chat_template(build_messages(row), tools=tools, tokenize=False, add_generation_prompt=True, enable_thinking=enable_thinking)
    return prompt, assistant_text(row["target"]) + "<|im_end|>"


def system_block_with_tools(tokenizer, sys_text: str, tools: list[dict[str, Any]]) -> str:
    """The exact system-message text the chat template builds with `tools`, so GRPO prompts (which bake tools into
    plain system text instead of enabling TRL's tool loop) tokenize identically to SFT prompts."""
    full = tokenizer.apply_chat_template([{"role": "system", "content": sys_text}, {"role": "user", "content": "x"}], tools=tools, tokenize=False)
    m = re.match(r"<\|im_start\|>system\n(.*?)<\|im_end\|>\n<\|im_start\|>user", full, re.S)
    if not m:
        raise RuntimeError("unexpected chat template layout; cannot extract system block")
    return m.group(1)


def grpo_rows(tokenizer, rows: list[dict[str, Any]], seed: int = 0, full_prob: float = 0.5) -> list[dict[str, Any]]:
    rng = random.Random(seed)
    out = []
    for r in rows:
        msgs = build_messages(r)
        tools = pick_tools(r, rng, full_prob, tool_platform(r))
        msgs[0] = {"role": "system", "content": system_block_with_tools(tokenizer, msgs[0]["content"], tools)}
        out.append({"id": r["id"], "prompt": msgs, "target": json.dumps(r["target"]), "source": r["source"]})
    return out


def load_planner_rows(paths: list[str], split: str | None = None) -> list[dict[str, Any]]:
    rows = []
    for p in paths:
        for r in read_jsonl(p):
            if split is None or r.get("split", "train") == split:
                rows.append(r)
    return rows


def mix(parts: dict[str, list[dict[str, Any]]], weights: dict[str, float], total: int, seed: int = 0) -> list[dict[str, Any]]:
    """Sample `total` rows across sources in proportion to `weights` (with replacement only if a source is short)."""
    rng = random.Random(seed)
    wsum = sum(weights.get(k, 0) for k in parts) or 1.0
    out: list[dict[str, Any]] = []
    for k, rows in parts.items():
        n = int(total * weights.get(k, 0) / wsum)
        if not rows or n <= 0:
            continue
        out.extend(rng.sample(rows, n) if n <= len(rows) else [rng.choice(rows) for _ in range(n)])
    rng.shuffle(out)
    return out
