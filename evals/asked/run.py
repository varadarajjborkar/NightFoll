#!/usr/bin/env python3
"""Follow-up sentences in the middle of a task: does the asked gate let the requests through and stop the talk?

python3 -I evals/asked/run.py <planner url> [code verdicts]
Code verdicts: NF_FOLLOWUPS=evals/asked/followups.jsonl NF_VERDICTS=out cargo test -p nightfoll-agent \
--features mock --lib followup_verdicts -- --ignored
The prompts are read from planner.rs, so the measurement is of the shipped words.
"""
import json
import re
import sys
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
SRC = (HERE.parents[1] / "agent/crates/nf-planner/src/planner.rs").read_text()


def prompt(name):
    text = re.search(rf'const {name}: &str = "(.*?)(?<!\\)";', SRC, re.S).group(1)
    return text.replace('\\"', '"')


SCHEMA = {"type": "object", "properties": {"words": {"type": "string"}, "asks": {"type": "boolean"}},
          "required": ["words", "asks"], "additionalProperties": False}


def asks(url, system, user):
    body = {"model": "poodle", "temperature": 0, "max_tokens": 200,
            "chat_template_kwargs": {"enable_thinking": False},
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
            "response_format": {"type": "json_schema",
                                "json_schema": {"name": "reply", "schema": SCHEMA, "strict": True}}}
    req = urllib.request.Request(url + "/v1/chat/completions", data=json.dumps(body).encode(),
                                 headers={"content-type": "application/json"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(json.load(r)["choices"][0]["message"]["content"])["asks"]


def main():
    url = sys.argv[1]
    rows = [json.loads(line) for line in open(HERE / "followups.jsonl")]
    code = open(sys.argv[2]).read().split() if len(sys.argv) > 2 else ["0"] * len(rows)
    arms = {"alone": [], "context": [], "context+code": []}
    for r, c in zip(rows, code):
        before = f'They asked: "{r["asked"]}" -> {r["did"]}\nIn front now: {r["front"]}\nThey now say: {r["say"]}'
        alone = asks(url, prompt("ASKS_PROMPT"), r["say"])
        ctx = asks(url, prompt("ASKS_PROMPT") + "\n" + prompt("ASKS_CHAIN"), before)
        for name, v in (("alone", alone), ("context", ctx), ("context+code", ctx or c == "1")):
            arms[name].append(v)
    for name, got in arms.items():
        blocked = [r["say"] for r, v in zip(rows, got) if r["label"] == "ask" and not v]
        passed = [r["say"] for r, v in zip(rows, got) if r["label"] == "talk" and v]
        n_ask = sum(r["label"] == "ask" for r in rows)
        print(f"{name:13} requests blocked {len(blocked)}/{n_ask}  talk passed {len(passed)}/{len(rows) - n_ask}")
        print("   blocked:", blocked)
        print("   passed:", passed)


if __name__ == "__main__":
    main()
