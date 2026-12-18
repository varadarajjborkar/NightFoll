#!/usr/bin/env python3
"""Evaluate vocabulary biasing by post-ASR lexicon snapping (mirrors nf-voice/src/lexicon.rs).

Takes saved hypotheses from results/<engine>_<set>.json, snaps spans of 1 to 3 words
to the closest lexicon entry (edit distance on letters or on a coarse phonetic key), then
rescores. The lexicon is the app/pane vocabulary the executor knows, so this is legitimate
at run time: the agent passes installed app names and settings panes.

Usage: lexicon_eval.py --engine parakeet [--set commands|indian]
"""
import argparse
import json
import os
import re

from common import DATA, load_set, score

APPS = ["Chrome", "Safari", "Slack", "Spotify", "Visual Studio Code", "Terminal", "Notes", "Calendar",
        "Finder", "Zoom", "WhatsApp", "Discord", "Photos", "Mail", "Messages", "Notion", "Figma",
        "Postman", "Firefox", "Telegram", "Camera", "AirPods", "Bluetooth", "Bengaluru", "GitHub", "YouTube"]
STOP = set("to a an of in on is for or at by and the it as be my me he we so no".split())
PROTECT = set("open quit close hide show turn on off the volume tab to by percent play pause next set up down "
              "of in a mute go for me take add remove from dock settings can you please hey lock sleep".split())


def lev(a, b):
    prev = list(range(len(b) + 1))
    for i, ca in enumerate(a, 1):
        cur = [i]
        for j, cb in enumerate(b, 1):
            cur.append(min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (ca != cb)))
        prev = cur
    return prev[-1]


def norm(s):
    return re.sub(r"[^a-z0-9]", "", s.lower())


def phon(s):
    s = norm(s)
    for a, b in [("ph", "f"), ("ck", "k"), ("c", "k"), ("q", "k"), ("x", "ks"), ("z", "s"), ("v", "f"),
                 ("w", "v"), ("gh", "g"), ("j", "g"), ("d", "t"), ("b", "p")]:
        s = s.replace(a, b)
    if not s:
        return s
    return s[0] + re.sub(r"[aeiouyh]", "", s[1:])


def snap(text, names, thr_l=0.26, thr_p=0.2):
    ents = [(n, norm(n), phon(n)) for n in names]
    words = text.split()
    out, i = [], 0
    while i < len(words):
        hit = None
        for span in (3, 2, 1):
            if i + span > len(words):
                continue
            cand_words = words[i:i + span]
            cand = norm("".join(cand_words))
            if len(cand) < 4 or (span == 1 and cand in PROTECT):
                continue
            if span > 1 and (norm(cand_words[0]) in STOP or norm(cand_words[-1]) in STOP):
                continue
            best = None
            for name, nn, pk in ents:
                if abs(len(cand) - len(nn)) > 3:
                    continue
                dl = lev(cand, nn) / max(len(cand), len(nn))
                dp = lev(phon(cand), pk) / max(len(phon(cand)), len(pk), 1)
                lim = 0.2 if len(nn) <= 5 else thr_l
                ok = dl <= lim or (dp <= thr_p and dl <= 0.4 and len(nn) > 5)
                if ok and len(nn) >= 4:
                    sc = min(dl, dp + 0.05)
                    if best is None or sc < best[0]:
                        best = (sc, name)
            if best:
                tail = re.search(r"[^A-Za-z0-9]*$", cand_words[-1]).group(0)
                hit = (span, best[1] + tail)
                break
        if hit:
            out.append(hit[1])
            i += hit[0]
        else:
            out.append(words[i])
            i += 1
    return " ".join(out)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--engine", default="parakeet")
    a = ap.parse_args()
    for s in ["commands", "indian"]:
        p = os.path.join(DATA, "results", f"{a.engine}_{s}.json")
        if not os.path.exists(p):
            continue
        rows = load_set(s)
        hy = [h["hyp"] for h in json.load(open(p))["hyps"]]
        base = score(rows, hy)
        new = score(rows, [snap(h, APPS) for h in hy])
        print(s, "base", {k: round(v, 4) for k, v in base.items()}, "snapped", {k: round(v, 4) for k, v in new.items()})


if __name__ == "__main__":
    main()
