"""Open-weight paraphrasing of NightFoll commands (optional, runs on the GPU host).

Serve a larger open model with vLLM (for example Qwen3.5-27B or Qwen3.6-35B-A3B on the L40S) and
point this script at its OpenAI-compatible endpoint. Paid or frontier endpoints are refused.

Safety net: a paraphrase is kept only if every slot value of the target call survives in it
(strings verbatim, case-insensitive; numbers as digits or number words), so labels stay correct
without trusting the model. Everything else about the target is unchanged.
"""

from __future__ import annotations

import argparse
import json
import random
import re
import urllib.request
from typing import Any

from .common import assert_open_endpoint, read_jsonl, write_jsonl
from .nf_commands import NUM_WORDS

PROMPT = """You rewrite spoken computer commands. Give {k} different natural ways a person might say this command out loud to a voice assistant. Vary wording, politeness and length. Some speakers use Indian English phrasing. Keep every application name, website, number, file name and quoted text exactly as given. Do not add new requests. Output only a JSON list of {k} strings.

Command: {utt}"""


def _number_forms(n: int) -> set[str]:
    forms = {str(n)}
    if n in NUM_WORDS:
        forms.add(NUM_WORDS[n])
    return forms


def slots_preserved(paraphrase: str, calls: list[dict[str, Any]]) -> bool:
    low = paraphrase.casefold()
    for c in calls:
        for k, v in c.get("arguments", {}).items():
            if isinstance(v, bool):
                continue
            if isinstance(v, str):
                if v.casefold() in ("window", "screen") and k == "target":
                    continue
                if k in ("pane", "display", "chord", "feature"):
                    continue  # canonical ids, not spoken verbatim
                if v.startswith("~/"):
                    v = v[2:]
                if v.casefold() not in low:
                    return False
            elif isinstance(v, (int, float)):
                n = abs(int(v))
                if k == "index" and n <= 7:
                    continue  # "third tab" etc.
                if k in ("delta", "percent", "limit") or n > 7:
                    if not any(re.search(rf"\b{re.escape(f)}\b", low) for f in _number_forms(n)):
                        if k == "delta" and n in (5, 10, 25):
                            continue  # default steps may be said as "a bit" or "a lot"
                        return False
    return True


def ask(base_url: str, model: str, utt: str, k: int, temperature: float = 0.9, timeout: float = 120) -> list[str]:
    assert_open_endpoint(base_url)
    body = {
        "model": model,
        "messages": [{"role": "user", "content": PROMPT.format(k=k, utt=utt)}],
        "temperature": temperature,
        "max_tokens": 400,
        "chat_template_kwargs": {"enable_thinking": False},
    }
    req = urllib.request.Request(base_url.rstrip("/") + "/chat/completions", data=json.dumps(body).encode(),
                                 headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        txt = json.loads(r.read())["choices"][0]["message"]["content"]
    m = re.search(r"\[.*\]", txt, re.S)
    if not m:
        return []
    try:
        out = json.loads(m.group(0))
    except json.JSONDecodeError:
        return []
    return [s.strip() for s in out if isinstance(s, str) and 2 < len(s) < 200]


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--in", dest="inp", required=True, help="JSONL from build_planner_data (nightfoll-templates rows)")
    ap.add_argument("--out", required=True)
    ap.add_argument("--base-url", default="http://127.0.0.1:8000/v1")
    ap.add_argument("--model", required=True, help="served name of the open model")
    ap.add_argument("--per-utterance", type=int, default=3)
    ap.add_argument("--fraction", type=float, default=0.35, help="fraction of train rows to paraphrase")
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args()
    rng = random.Random(a.seed)
    rows = [r for r in read_jsonl(a.inp) if r.get("source") == "nightfoll-templates"]
    kept = 0
    out = []
    for r in rows:
        if r["split"] != "train" or rng.random() > a.fraction or r["target"]["kind"] != "calls":
            continue
        try:
            cands = ask(a.base_url, a.model, r["messages"][0]["content"], a.per_utterance)
        except Exception as e:  # network or server hiccup: skip this row, keep going
            print("skip:", e)
            continue
        for j, c in enumerate(cands):
            if slots_preserved(c, r["target"]["calls"]):
                nr = dict(r)
                nr["id"] = f"{r['id']}-p{j}"
                nr["source"] = "nightfoll-paraphrase"
                nr["messages"] = [{"role": "user", "content": c}]
                out.append(nr)
                kept += 1
    write_jsonl(a.out, out)
    print(f"wrote {kept} paraphrases to {a.out}")


if __name__ == "__main__":
    main()
