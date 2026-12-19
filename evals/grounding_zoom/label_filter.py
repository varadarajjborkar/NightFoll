#!/usr/bin/env python3
"""Label-quality filter for grounding rows (instruction, box, element text, role).

Flags are cheap and need no model. `score_rows` returns, per row, the list of flags; a row is dropped from
training when `drop(flags)` is true. Used on the audited GUIrilla test rows to measure precision and recall
(`--audit`), and meant to be applied by the data workstream to training rows with the same fields.

Rules
  size      box outside the image, area under 0.005 percent or over 60 percent of the image, or a side under 4 px.
  aspect    box thinner than 1:25 or wider than 25:1 (stray lines, separators).
  mismatch  instruction and element text disagree: the element text has content words and none of them
            (after light stemming and the synonym table) shares a stem with the instruction.
  verb      the instruction names a control word (close, minimize, maximize, cancel, ok, save, open,
            delete, add, remove, search, play, pause, next, back, done, restore, sort, export, import)
            and the element text names a different control word from the same table, with no overlap.
  role      the role says Text or Image and the instruction asks to press, toggle or switch it, or the role
            is a checkbox or radio and the instruction asks to open or close something.
Drop when: size or aspect, or verb, or (mismatch and the element text is a word, not an icon name).
Rows with empty element text are never dropped for mismatch (icons are common and mostly correct).

Measured on the 260 audited GUIrilla test rows (160 misses of base or v2, 100 random hits): the drop rule
removes 29 of 52 wrong labels (recall 0.56) and 12 of 186 valid rows (6.5 percent), but it also drops 23 of
240 unaudited both-hit rows, so on its own it is a weak screen. Combined with a model miss (drop only rows the
current best model misses) it removes 28 of 49 wrong labels among v2 misses with 4 valid rows lost.

  label_filter.py --audit guirilla_test_clean.jsonl
  label_filter.py --rows rows.jsonl --out kept.jsonl --report report.json
"""
import argparse, json, re
from collections import Counter

STOP = set("a an the of to in on at for and or with from by this that these those it its is be as into your my "
           "current selected specific new existing all any one app application window screen button menu item "
           "option options page view section list field text tab icon link toggle checkbox control pop up popup "
           "select click press tap choose open show go set enable disable turn use make start".split())
# Words in one class count as the same concept; a control class is also used by the verb rule.
CLASSES = [
    ("close", "close dismiss exit quit ok okay confirm accept done finish complete yes"),
    ("cancel", "cancel abort discard no"),
    ("add", "add create insert plus new import open attach choose"),
    ("delete", "remove delete erase clear trash"),
    ("buy", "buy purchase subscribe subscription unlock upgrade continue pay trial premium"),
    ("play", "play start launch run begin resume"),
    ("pause", "pause stop halt"),
    ("search", "search find look"),
    ("settings", "settings preferences options config configure gear"),
    ("next", "next forward"),
    ("back", "back previous prev return"),
    ("minimize", "minimize"), ("maximize", "maximize zoom fullscreen"), ("restore", "restore reset revert"),
    ("save", "save store"), ("export", "export download share"), ("sort", "sort order"),
    ("folder", "folder where location destination directory documents"),
]
SYN = {w: name for name, ws in CLASSES for w in ws.split()}
CONTROL = {"close", "cancel", "minimize", "maximize", "restore", "pause", "back", "next", "delete", "save",
           "search", "buy", "settings", "sort", "export"}


def stem(w):
    w = w.lower()
    for suf in ("ing", "ies", "es", "ed", "s"):
        if len(w) > len(suf) + 2 and w.endswith(suf):
            return w[: -len(suf)] + ("y" if suf == "ies" else "")
    return w


def words(s):
    s = re.sub(r"[_\-/]", " ", s or "")
    s = re.sub(r"([a-z])([A-Z])", r"\1 \2", s)
    return [w for w in re.findall(r"[A-Za-z]+", s) if len(w) > 1]


def content(s):
    out = set()
    for w in words(s):
        lw = w.lower()
        if lw in STOP:
            continue
        out.add(SYN.get(lw, stem(lw)))
    return out


def element_text(r):
    t = r.get("text") or ""
    t = re.sub(r"^(button|pop up button|menu item|menu button|tab|radio button|checkbox|toggle button|link|text|icon|image|switch|group|show|sort button)\s+", "", t, flags=re.I)
    t = re.sub(r"\[[^\]]*\]", " ", t)
    return t


def flags_for(r):
    f = []
    W, H = r["width"], r["height"]
    x0, y0, x1, y1 = r["bbox"]
    bw, bh = x1 - x0, y1 - y0
    area = bw * bh / (W * H)
    if x0 < -1 or y0 < -1 or x1 > W + 1 or y1 > H + 1 or bw < 4 or bh < 4 or area < 5e-5 or area > 0.6:
        f.append("size")
    if bw > 0 and bh > 0 and (bw / bh > 25 or bh / bw > 25):
        f.append("aspect")
    ins, el = content(r["instruction"]), content(element_text(r))
    insw = {SYN.get(w.lower(), stem(w.lower())) for w in words(r["instruction"])}
    if el and ins and not (el & ins) and not (el & insw):
        f.append("mismatch")
    ci, ce = (ins | insw) & CONTROL, el & CONTROL
    if ci and ce and not (ci & ce) and not (el & ins):
        f.append("verb")
    role = (r.get("role") or "").lower()
    low = r["instruction"].lower()
    if role in ("text", "image") and re.match(r"(press|toggle|switch|click|tap)\b", low) and not el & ins:
        f.append("role")
    if re.search(r"checkbox|radio", role) and re.match(r"(open|close|show|hide|expand)\b", low) and not el & ins:
        f.append("role")
    return f


def drop(flags, r):
    if "size" in flags or "aspect" in flags or "verb" in flags:
        return True
    if "mismatch" in flags and len(element_text(r).split()) >= 1 and not re.search(r"[^\x00-\x7f]", element_text(r)):
        return True
    return False


def score_rows(rows):
    return [(r, flags_for(r)) for r in rows]


def audit(path):
    rows = [json.loads(l) for l in open(path)]
    a = [r for r in rows if r["audit"] in ("valid", "wrong_label", "ambiguous")]
    c = Counter()
    for r, f in score_rows(a):
        c[(r["audit"], drop(f, r))] += 1
    wrong = c[("wrong_label", True)] + c[("wrong_label", False)]
    valid = c[("valid", True)] + c[("valid", False)]
    amb = c[("ambiguous", True)] + c[("ambiguous", False)]
    tp, fp = c[("wrong_label", True)], c[("valid", True)]
    res = {"audited": len(a), "wrong": wrong, "valid": valid, "ambiguous": amb,
           "dropped_wrong": tp, "dropped_valid": fp, "dropped_ambiguous": c[("ambiguous", True)],
           "recall_on_wrong": round(tp / max(wrong, 1), 3),
           "precision": round(tp / max(tp + fp + c[("ambiguous", True)], 1), 3),
           "valid_kept_rate": round(1 - fp / max(valid, 1), 3)}
    fl = Counter()
    for r, f in score_rows(a):
        for x in f:
            fl[(x, r["audit"])] += 1
    res["flags"] = {f"{k[0]}:{k[1]}": v for k, v in sorted(fl.items())}
    return res


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--audit"); ap.add_argument("--rows"); ap.add_argument("--out"); ap.add_argument("--report")
    a = ap.parse_args()
    if a.audit:
        print(json.dumps(audit(a.audit), indent=1)); return
    rows = [json.loads(l) for l in open(a.rows)]
    kept, rep = [], Counter()
    for r, f in score_rows(rows):
        for x in f:
            rep["flag_" + x] += 1
        if drop(f, r):
            rep["dropped"] += 1
        else:
            kept.append(r)
    with open(a.out, "w") as o:
        for r in kept:
            o.write(json.dumps(r, ensure_ascii=False) + "\n")
    rep["rows"] = len(rows); rep["kept"] = len(kept)
    if a.report:
        json.dump(dict(rep), open(a.report, "w"), indent=1)
    print(dict(rep))


if __name__ == "__main__":
    main()
