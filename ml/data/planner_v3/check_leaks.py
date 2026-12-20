#!/usr/bin/env python3
"""Leak and sanity check of the four planner v3 sources (demo_patterns, compose_send, os_terms, macos_gui).

  python3 -I ml/data/planner_v3/check_leaks.py [--dir ~/nightfoll-data/datasets/planner_v3]

Checks (exit status 1 when one fails):
1. no request equals a sealed or held-out utterance, exactly (normalised), by hash, or by its core (fillers, politeness, stutters removed):
   sealed suite, held-out phrasing, A/B dev, os_terms cases, live demo regression, context rows;
2. no train or val request equals an eval request (control rows excepted);
3. held-out vocabulary: the eval-only phrases of every `Vocab` (frames, verbs, fillers, farewells, ...) never occur in a train or val request;
4. rows are well formed (system text, one user message, valid tool calls against spec/tools, ids unique) and every ui_type text is a verbatim span of the request.
"""

from __future__ import annotations

import argparse
import json
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import common as C  # noqa: E402
import build_compose_send  # noqa: E402,F401  (registers its vocabularies)
import build_demo_patterns  # noqa: E402,F401
import build_os_terms  # noqa: E402,F401
import importlib.util  # noqa: E402

# macos_gui is built by ml/data/macos_gui/build.py (module stem "build": its Vocabs carry owner "build")
_spec = importlib.util.spec_from_file_location("build_macos_gui", Path(__file__).resolve().parents[1] / "macos_gui" / "build.py")
_mod = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_mod)
from common import ToolCall, core, norm, nhash, validate_call  # noqa: E402

SOURCES = ("demo_patterns", "compose_send", "os_terms", "macos_gui")
PHONE_INDEX = C.tool_index(json.load(open(C.REPO / "spec" / "proposals" / "tools.0.4.0-android.json")))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--dir", default=str(C.OUT))
    ap.add_argument("--max-print", type=int, default=8)
    a = ap.parse_args()
    d = Path(a.dir)
    block = C.blocked_texts()
    block_cores = {c for c in (core(b) for b in block) if len(c.split()) >= 2}
    hashes = C.blocked_hashes()
    rows: dict[str, list[dict]] = {}
    for s in SOURCES:
        p = d / f"{s}.jsonl"
        rows[s] = [json.loads(l) for l in open(p) if l.strip()]
    fails: Counter = Counter()
    notes: dict[str, list[str]] = defaultdict(list)

    def fail(kind: str, msg: str) -> None:
        fails[kind] += 1
        if len(notes[kind]) < a.max_print:
            notes[kind].append(msg)

    ids: set[str] = set()
    for s, rs in rows.items():
        for r in rs:
            n = norm(r["request"])
            if r["id"] in ids:
                fail("duplicate_id", r["id"])
            ids.add(r["id"])
            if n in block:
                fail("sealed_exact", f"{s}: {r['request']!r}")
            elif nhash(r["request"]) in hashes:
                fail("sealed_hash", f"{s}: {r['request']!r}")
            elif core(r["request"]) in block_cores:
                fail("sealed_core", f"{s}: {r['request']!r}")
            if not r.get("system") or len(r["messages"]) != 1 or r["messages"][0]["role"] != "user":
                fail("malformed", r["id"])
            t = r["target"]
            if t["kind"] == "calls":
                for c in t["calls"]:
                    pr = validate_call(ToolCall(c["name"], c["arguments"]), C.TOOLS)
                    if pr:
                        fail("invalid_call", f"{r['id']} {c} {pr}")
                    if c["name"] == "ui_type" and s != "os_terms":
                        if core(c["arguments"]["text"]) not in core(r["request"]):
                            fail("not_verbatim", f"{s}: {r['request']!r} -> {c['arguments']['text']!r}")
            elif not t.get("text"):
                fail("malformed", r["id"] + " empty reply")
        ev = {norm(r["request"]) for r in rs if r["split"] == "eval"}
        evc = {core(r["request"]) for r in rs if r["split"] == "eval"}
        for r in rs:
            if r["split"] != "eval" and r.get("category") != "control":
                if norm(r["request"]) in ev:
                    fail("train_in_eval", f"{s}: {r['request']!r}")
                elif core(r["request"]) in evc and len(core(r["request"]).split()) >= 4:
                    fail("train_in_eval_core", f"{s}: {r['request']!r}")
    # held-out vocabulary: an eval-only phrase of a vocabulary never occurs in a train or val request of a source that uses the vocabulary
    own = {"build_demo_patterns": SOURCES, "pools": SOURCES, "common": SOURCES, "build_compose_send": ("compose_send",), "build_os_terms": ("os_terms",), "build": ("macos_gui",)}
    held = [(v, it, C.phrase_regex(it)) for v in C.Vocab.registry if v.check for it in v.eval]
    held = [(v, it, rx) for v, it, rx in held if rx is not None]
    for v, it, rx in held:
        for s in own.get(v.owner, SOURCES):
            for r in rows[s]:
                if r["split"] != "eval" and rx.search(norm(r["request"])):
                    fail("heldout_vocab_in_train", f"{v.name}: {it!r}  e.g. {s}: {r['request']!r}")
                    break
    checked = len(held)
    # phone_commands (platform android, no system field: the trainer renders the Android prompt from the device context)
    pp = d / "phone_commands.jsonl"
    phone = [json.loads(l) for l in open(pp) if l.strip()] if pp.exists() else []
    pev = {norm(r["request"]) for r in phone if r["split"] == "eval"}
    pevc = {core(r["request"]) for r in phone if r["split"] == "eval"}
    for r in phone:
        n = norm(r["request"])
        if n in block or nhash(r["request"]) in hashes or core(r["request"]) in block_cores:
            fail("sealed_phone", repr(r["request"]))
        if r["split"] != "eval" and (n in pev or (len(core(r["request"]).split()) >= 4 and core(r["request"]) in pevc)):
            fail("train_in_eval_phone", repr(r["request"]))
        if r["platform"] != "android" or "device" not in r["context"] or r["id"] in ids:
            fail("malformed_phone", r["id"])
        ids.add(r["id"])
        for c in r["target"].get("calls", []):
            pr = validate_call(ToolCall(c["name"], c["arguments"]), PHONE_INDEX)
            if pr:
                fail("invalid_phone_call", f"{r['id']} {c} {pr}")
    print(json.dumps({"checked_sources": {**{s: len(rs) for s, rs in rows.items()}, "phone_commands": len(phone)}, "heldout_phrases_checked": checked, "failures": dict(fails)}, indent=1))
    for k, v in notes.items():
        print(f"-- {k}")
        for m in v:
            print("   ", m)
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
