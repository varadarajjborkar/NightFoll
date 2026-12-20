"""Shared pieces of the three planner v3 builders (demo_patterns, compose_send, os_terms).

- `render` runs the production renderer (`planner_prompt` example of nightfoll-agent) so every row carries the exact system
  text (`Planner::system_text`: prompt v3 plus the `[os]` block) and user message (`build_user_message` with the `os terms:` lookup).
- `Vocab` splits a pool of surface forms into a train part and a held-out part by hash, so an eval row can use wording and
  vocabulary that never occur in train; `check_leaks.py` verifies it.
- `blocked_texts` collects every utterance of the sealed and held-out suites; rows with the same normalised text are dropped.
"""

from __future__ import annotations

import hashlib
import json
import os
import random
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
sys.path.insert(0, str(REPO / "ml" / "train"))
sys.path.insert(0, str(REPO / "ml" / "data" / "context_block"))

from nf_train.toolcalls import ToolCall, tool_index, validate_call  # noqa: E402

DATA = Path(os.path.expanduser("~/nightfoll-data"))
OUT = DATA / "datasets" / "planner_v3"
TOOLS = tool_index()


def norm(s: str) -> str:
    return re.sub(r"[^a-z0-9]+", " ", s.casefold()).strip()


_NOISE = {"uh", "um", "uhh", "umm", "hmm", "erm", "ahh", "ah", "so", "like", "yeah", "okay", "ok", "hey", "yo", "please", "nightfoll", "right", "yep", "mhm", "mm", "hmmm", "well",
          "basically", "alright", "all", "the", "a", "an", "my", "you", "know", "i", "mean", "sort", "of", "thanks", "there", "mm hmm", "huh"}


def core(s: str) -> str:
    """Normalised text without fillers, politeness, stutters and repeats: two utterances with the same core are the same request spoken differently."""
    toks = norm(s).split()
    out: list[str] = []
    for i, t in enumerate(toks):
        if t in _NOISE:
            continue
        if len(t) == 1 and i + 1 < len(toks) and toks[i + 1].startswith(t):
            continue
        if out and out[-1] == t:
            continue
        out.append(t)
    return " ".join(out)


def nhash(s: str) -> str:
    return hashlib.sha256(norm(s).encode()).hexdigest()


def h32(s: str) -> int:
    return int(hashlib.sha256(s.encode()).hexdigest()[:8], 16)


def pick(rng: random.Random, xs):
    return xs[rng.randrange(len(xs))]


# ---------------------------------------------------------------- vocabulary split

class Vocab:
    """A pool of strings with a deterministic held-out part (about `frac` of the items, by hash)."""

    registry: list["Vocab"] = []

    def __init__(self, name: str, items: list[str], frac: float = 0.25, check: bool = True):
        self.name = name
        self.eval = [x for x in items if h32(name + "|" + x) % 100 < frac * 100]
        self.train = [x for x in items if x not in self.eval]
        if len(items) < 4:  # tiny pool: shared by train and eval (not checked)
            self.eval, self.train, check = list(items), list(items), False
        elif not self.eval:  # keep the last item for eval
            self.eval, self.train = items[-1:], items[:-1]
        self.check = check
        self.owner = Path(sys._getframe(1).f_code.co_filename).stem
        Vocab.registry.append(self)

    def __call__(self, mode: str) -> list[str]:
        return self.eval if mode == "eval" else self.train

    def pick(self, rng: random.Random, mode: str) -> str:
        return pick(rng, self(mode))


def eval_only_phrases() -> dict[str, list[str]]:
    return {v.name: v.eval for v in Vocab.registry if v.check}


def phrase_regex(item: str) -> "re.Pattern | None":
    """Regex of an eval-only fixed phrase (3 or more words, 10 or more letters). Templates with placeholders are held out by construction (the generator draws them
    from the train or the eval part of their vocabulary by mode), and names and short verbs are pools, not phrases: both give None."""
    if "{" in item or len(norm(item).split()) < 3 or len(norm(item).replace(" ", "")) < 10:
        return None
    return re.compile(rf"(?<![a-z0-9]){re.escape(norm(item)).replace(chr(92) + ' ', chr(92) + 's+')}(?![a-z0-9])")


def heldout_regexes(owner_sources: str | None = None) -> list[tuple[str, str, "re.Pattern"]]:
    """(vocab, item, regex) of every eval-only phrase of the vocabularies registered so far (those a builder imports)."""
    out = []
    for name, items in eval_only_phrases().items():
        for it in items:
            rx = phrase_regex(it)
            if rx is not None:
                out.append((name, it, rx))
    return out


# ---------------------------------------------------------------- calls

def call(name: str, **args) -> dict:
    problems = validate_call(ToolCall(name, args), TOOLS)
    if problems:
        raise AssertionError(f"invalid call {name} {args}: {problems}")
    return {"name": name, "arguments": args}


def calls_target(*cs: dict) -> dict:
    return {"kind": "calls", "calls": list(cs)}


def reply(text: str) -> dict:
    return {"kind": "no_tool", "text": text}


def ask(text: str) -> dict:
    assert "?" in text
    return {"kind": "clarify", "text": text}


# ---------------------------------------------------------------- production rendering

def helper(name: str) -> Path:
    for base in (os.environ.get("CARGO_TARGET_DIR"), str(REPO / "agent" / "target")):
        if base and (Path(base) / "release" / "examples" / name).exists():
            return Path(base) / "release" / "examples" / name
    subprocess.run(["cargo", "build", "--release", "-p", "nightfoll-agent", "--example", name, "--manifest-path", str(REPO / "agent" / "Cargo.toml")], check=True)
    return REPO / "agent" / "target" / "release" / "examples" / name


def _batch(exe: Path, reqs: list[dict]) -> list[dict]:
    out: list[dict] = []
    for i in range(0, len(reqs), 2000):
        chunk = reqs[i:i + 2000]
        p = subprocess.run([str(exe)], input="\n".join(json.dumps(r) for r in chunk) + "\n", capture_output=True, text=True, check=True)
        got = [json.loads(x) for x in p.stdout.splitlines()]
        if len(got) != len(chunk) or any("error" in g for g in got):
            raise RuntimeError("renderer failed: " + str([g for g in got if "error" in g][:2]))
        out.extend(got)
    return out


def render(reqs: list[dict]) -> list[dict]:
    """reqs: {platform, request, snapshot?, recent?, context_block?, version?, os_knowledge?} -> {system, user, lookup}."""
    return _batch(helper("planner_prompt"), reqs)


def render_blocks(reqs: list[dict]) -> list[dict]:
    """context_render passthrough: {request, machine, snapshot, app_names, platform} -> {block, ...}."""
    return _batch(helper("context_render"), reqs)


# ---------------------------------------------------------------- sealed and held-out texts

def blocked_texts() -> set[str]:
    """Normalised texts of every sealed or held-out utterance (sealed suite, held-out phrasing, os_terms cases, demo regression, context rows)."""
    out: set[str] = set()

    def add(t):
        if isinstance(t, str) and t.strip():
            out.add(norm(t))

    for p in (REPO / "evals" / "commands" / "suite.v1.jsonl", REPO / "evals" / "os_terms" / "cases.jsonl", REPO / "evals" / "live" / "demo_regression.jsonl",
              REPO / "evals" / "context" / "rows.jsonl"):
        if p.exists():
            for l in open(p):
                if l.strip():
                    add(json.loads(l).get("text"))
    for n in ("sealed_test", "heldout_phrasing", "dev"):
        p = DATA / "datasets" / "ab" / f"{n}.jsonl"
        if p.exists():
            for l in open(p):
                if l.strip():
                    for m in json.loads(l).get("messages", []):
                        if m.get("role") == "user":
                            add(m["content"])
    return out


def blocked_hashes() -> set[str]:
    p = DATA / "datasets" / "ab" / "exclude_hashes.txt"
    return {l.strip() for l in open(p) if l.strip()} if p.exists() else set()


# ---------------------------------------------------------------- speech style

FILL_TRAIN = Vocab("fillers", ["uh", "um", "uhh", "hmm", "so", "like", "you know", "okay so", "yeah", "all right", "anyways"], 0.0)
FILL_EVAL = ["erm", "ahh", "i mean like", "right so", "well", "basically", "sort of"]
TAIL_TRAIN = ["Mm-hmm.", "Yeah.", "Okay.", "Right.", "Yeah, thanks.", "Uh-huh."]
TAIL_EVAL = ["Mhm.", "There.", "Yep.", "Thanks."]


def disfluent(rng: random.Random, core: str, mode: str, p: float = 0.7) -> str:
    """Speech-to-text style of a spoken request: a leading filler, a filler or stutter in the middle, a trailing backchannel, capitalised, punctuated."""
    fillers = FILL_EVAL if mode == "eval" else FILL_TRAIN.train
    tails = TAIL_EVAL if mode == "eval" else TAIL_TRAIN
    words = core.split()
    if rng.random() < p and len(words) > 3:
        i = rng.randrange(1, len(words))
        r = rng.random()
        if r < 0.5:
            words.insert(i, pick(rng, [f for f in fillers if len(f.split()) == 1] or fillers))
        elif r < 0.75:
            words.insert(i, words[i][0])  # stutter: "c could"
        else:
            words.insert(i, words[i])  # repeat: "I I"
    s = " ".join(words)
    if rng.random() < p:
        s = f"{pick(rng, [f for f in fillers if len(f.split()) == 1] or fillers)} {s}"
    s = s[0].upper() + s[1:]
    s += pick(rng, ["?", "?", "."]) if core.lower().startswith(("could", "can", "would")) else pick(rng, [".", "", "."])
    if rng.random() < 0.18:
        s += " " + pick(rng, tails)
    return s


# ---------------------------------------------------------------- rows

def make_row(source: str, category: str, platform: str, split: str, rendered: dict, request: str, target: dict, history: list[dict] | None = None, **extra) -> dict:
    msgs = [{"role": "user", "content": rendered["user"]}]
    if history:
        msgs = history
    rid = hashlib.sha256((source + platform + split + rendered["user"] + json.dumps(target, sort_keys=True) + json.dumps(history or [])).encode()).hexdigest()[:12]
    row = {"id": f"{source}-{rid}", "source": source, "category": category, "platform": platform, "context": {"platform": platform},
           "system": rendered["system"], "system_prompt_version": 3, "messages": msgs, "tools": "nightfoll", "target": target, "split": split,
           "request": request}
    row.update(extra)
    return row


def write_jsonl(path: Path, rows: list[dict]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")


def front_snapshot(rng: random.Random, platform: str, app: str | None = None, title: str | None = None) -> dict:
    mac = ["Safari", "Google Chrome", "Finder", "Notes", "Slack", "Terminal", "Mail", "Preview", "Visual Studio Code", "Messages", "Calendar", "Spotify"]
    win = ["Microsoft Edge", "Google Chrome", "File Explorer", "Notepad", "Slack", "Windows Terminal", "Outlook", "Microsoft Word", "Teams", "Spotify"]
    s = {"frontmost_app": app or pick(rng, mac if platform == "macos" else win)}
    if title:
        s["window_title"] = title
    elif rng.random() < 0.5:
        s["window_title"] = pick(rng, ["Untitled", "Inbox", "Downloads", "notes.txt", "Home", "Documents", "General", "Projects", "Draft"])
    return s


def split_counts(rows: list[dict]) -> dict:
    from collections import Counter
    return {"rows": len(rows), "by_split": dict(Counter(r["split"] for r in rows)), "by_category": dict(Counter(r["category"] for r in rows)),
            "by_platform": dict(Counter(r["platform"] for r in rows)),
            "by_target": dict(Counter(r["target"]["kind"] for r in rows))}


def finalize(rows: list[dict], seed: int, val_frac: float = 0.04) -> list[dict]:
    """Drop blocked and cross-split duplicate requests, assign val from train by hash. Returns the kept rows (dropped counts in `finalize.dropped`)."""
    from collections import Counter
    block, hashes = blocked_texts(), blocked_hashes()
    block_cores = {c for c in (core(b) for b in block) if len(c.split()) >= 2}
    held = heldout_regexes()
    dropped: Counter = Counter()
    seen_eval = {norm(r["request"]) for r in rows if r["split"] == "eval"}
    seen_eval_core = {core(r["request"]) for r in rows if r["split"] == "eval"}
    keep, seen = [], set()
    for r in rows:
        n = norm(r["request"])
        if n in block or nhash(r["request"]) in hashes or core(r["request"]) in block_cores:
            dropped["sealed_or_heldout_collision"] += 1
            continue
        if r["split"] != "eval" and any(rx.search(n) for _, _, rx in held):
            dropped["heldout_phrase_in_train"] += 1
            continue
        key = (r["split"], n, json.dumps(r["target"], sort_keys=True), r["system"][-40:], r["messages"][-1]["content"] if len(r["messages"]) > 1 else "")
        if r["split"] == "train" and r.get("category") != "control" and (n in seen_eval or (len(core(r["request"]).split()) >= 3 and core(r["request"]) in seen_eval_core)):
            dropped["train_text_in_eval"] += 1
            continue
        if key in seen:
            dropped["duplicate"] += 1
            continue
        seen.add(key)
        if r["split"] == "train" and h32(f"val{seed}|{n}") % 1000 < val_frac * 1000:
            r = dict(r, split="val")
        keep.append(r)
    finalize.dropped = dict(dropped)  # type: ignore[attr-defined]
    return keep
