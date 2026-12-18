"""Shared helpers for the STT benchmark: manifests, text normalisation, scoring."""
import json
import os
import re

import jiwer
import soundfile as sf
from whisper_normalizer.english import EnglishTextNormalizer

DATA = os.path.expanduser("~/nightfoll-data/voice")
HERE = os.path.dirname(os.path.abspath(__file__))
_norm = EnglishTextNormalizer()


def normalise(s: str) -> str:
    s = _norm(s)
    return re.sub(r"\s+", " ", s).strip()


def load_set(name: str, limit: int = 0):
    """Return list of dicts with id, path, text, entities (commands only)."""
    if name == "commands":
        man, d = os.path.join(HERE, "commands.jsonl"), os.path.join(DATA, "commands")
    elif name == "user":
        man, d = os.path.join(DATA, "user", "manifest.jsonl"), os.path.join(DATA, "user")
    else:
        man, d = os.path.join(HERE, "indian_en.jsonl"), os.path.join(DATA, "indian_en")
    rows = []
    for line in open(man):
        r = json.loads(line)
        r["path"] = os.path.join(d, r["id"] + ".wav")
        rows.append(r)
    return rows[:limit] if limit else rows


def read_audio(path):
    a, sr = sf.read(path, dtype="float32")
    assert sr == 16000
    return a if a.ndim == 1 else a.mean(1)


def entity_hit(hyp: str, ents) -> float:
    """Fraction of entities present in hyp (spaces and hyphens ignored)."""
    h = re.sub(r"[\s\-]", "", normalise(hyp))
    if not ents:
        return 1.0
    return sum(re.sub(r"[\s\-]", "", normalise(e)) in h for e in ents) / len(ents)


def score(rows, hyps):
    """rows: manifest rows, hyps: transcripts. Returns aggregate WER, exact-match, entity accuracy."""
    refs = [normalise(r["text"]) for r in rows]
    hs = [normalise(h) for h in hyps]
    out = jiwer.process_words(refs, hs)
    n = sum(len(r.split()) for r in refs)
    res = {"wer": (out.substitutions + out.deletions + out.insertions) / n,
           "exact": sum(a == b for a, b in zip(refs, hs)) / len(refs)}
    if "entities" in rows[0]:
        res["entity_acc"] = sum(entity_hit(h, r["entities"]) for h, r in zip(hyps, rows)) / len(rows)
    return res
