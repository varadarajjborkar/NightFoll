#!/usr/bin/env python3
"""Export the dev variations in the planner LoRA's training format. Nothing is trained here.

    python3 evals/demo_variants/export.py --system ~/nightfoll-data/datasets/planner_v3/macos_gui.jsonl --out x.jsonl

One row per utterance of dev.jsonl (never the seed or held-out sets). The system prompt is copied
from an existing v3 row. The [context] block is built from the fake screen and is NOT the block the
agent sends today: replace it with recorded prompts before any training run.
"""
import argparse, json, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import world as W  # noqa: E402

SIMPLE = {"focus": "app_open", "quit": "app_quit", "close": "window_close", "minimize": "window_minimize",
          "hide": "app_hide"}


def call(name, **args):
    return {"name": name, "arguments": args}


def ref_for(screen, key):
    _, refs = screen.tree()
    for ref, e in refs.items():
        if e.key == key:
            return ref
    e = screen.find(key)
    return f"screen:{e.label or e.draw or e.icon}" if e else f"screen:{key}"


def calls(step, screen):
    op = step["op"][0] if isinstance(step["op"], list) else step["op"]
    if op in SIMPLE:
        return [call(SIMPLE[op], app=step["app"])]
    if op in ("volume", "brightness"):
        return [call("audio_change_volume" if op == "volume" else "display_change_brightness", delta=step["delta"])]
    if op == "url":
        return [call("browser_open_url", url=step["url"].replace("\\", ""))]
    if op == "click":
        return [call("ui_click", ref=ref_for(screen, step["key"]))]
    if op == "type":
        return [call("ui_type", text=step["text"], ref=ref_for(screen, step["field"]))]
    if op == "scroll":
        args = {"dy": -600 if step["dir"] == "up" else 600}
        if "pane" in step:
            args["ref"] = ref_for(screen, step["pane"])
        return [call("ui_scroll", **args)]
    if op == "key":
        chord = step["chord"][0] if isinstance(step["chord"], list) else step["chord"]
        return [call("ui_key", chord=chord)]
    raise ValueError(f"no tool for {op}")


def target(expect, screen):
    if "none" in expect:
        return {"kind": "no_tool", "text": "Okay."}
    if "ask" in expect:
        return {"kind": "clarify", "text": "Which one do you mean?"}
    if "closed" in expect:
        return {"kind": "calls", "calls": [call("browser_tab_close", match=t) for t in expect["closed"]]}
    return {"kind": "calls", "calls": [c for s in expect["act"][0] for c in calls(s, screen)]}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--system", required=True)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    with open(a.system) as f:
        first = json.loads(f.readline())
    n = 0
    with open(a.out, "w") as out:
        for line in open(HERE / "dev.jsonl"):
            case, before = json.loads(line), []
            for i, t in enumerate(case["turns"]):
                s = W.build(t["world"]["front"], t["say"])
                lines = ["[context]", "platform: macos", f"frontmost: {s.app}",
                         f'now: front app {s.app}; window "{s.title}"', "screen:", s.tree()[0]]
                lines += [f"just before: {x}" for x in before[-2:]]
                text = "\n".join(lines + ["[request]", t["say"]])
                out.write(json.dumps({"id": f"demo_variants-{case['id']}-{i}", "source": "demo_variants",
                                      "category": case["family"], "platform": "macos", "split": "train",
                                      "system": first["system"], "system_prompt_version": first["system_prompt_version"],
                                      "tools": first["tools"], "request": t["say"],
                                      "messages": [{"role": "user", "content": text}],
                                      "target": target(t["expect"], s)}) + "\n")
                before.append(t["say"])
                n += 1
    print(f"{n} rows to {a.out}")


if __name__ == "__main__":
    main()
