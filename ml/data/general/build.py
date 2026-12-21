#!/usr/bin/env python3
"""General text-answer rows for the planner mix (guard against forgetting and against refusing plain questions).

Every row is a planner row of ml/train whose target is a short text answer and no tool call, asked through the NightFoll
system prompt with the full tool catalogue (tools "nightfoll"), so the model learns that a plain question gets an answer
even when tools are available. No model and no API is used. Sources:

  arith   generated arithmetic, percentages, units, time, spelling (exact answers by construction)
  facts   a hand-written table of capitals, symbols, science and language facts (about 150 entries, several phrasings)
  trans   a hand-written phrase table (Spanish, French, German, Italian, Portuguese, Hindi), several phrasings
  arc     AI2 ARC train split (CC BY-SA 4.0): the question with its choices, answered with the letter and the choice text
  dolly   databricks-dolly-15k (CC BY-SA 3.0), open_qa and general_qa rows without context and with a short reply

Excluded: every item of the forgetting probe (requests, ARC questions, by normalised text hash), every utterance hash in the
exclude file passed with --exclude, replies over 220 characters, URLs, and anything that asks for long writing (poems, stories,
jokes: the product says "I can't write long text" for those, and nightfoll.jsonl keeps that behaviour).

  python3 -I ml/data/general/build.py --src ~/nightfoll-data/datasets/general_src --out ~/nightfoll-data/datasets/planner/general.jsonl \
      --exclude ~/nightfoll-data/datasets/ab/exclude_hashes.txt --probe ml/train/data/probes/forgetting --n 3200
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import random
import re
from collections import Counter

FRONT_MAC = ["Safari", "Finder", "Notes", "Slack", "Google Chrome", "Mail", "Terminal", "Visual Studio Code", "Preview", "Calendar"]
FRONT_WIN = ["Microsoft Edge", "File Explorer", "Notepad", "Slack", "Google Chrome", "Outlook", "Windows Terminal", "Visual Studio Code", "Teams", "Settings"]
FILLERS_PRE = ["", "", "", "", "please ", "hey, ", "can you tell me ", "quick question: ", "nightfoll, ", "i was wondering, ", "okay so "]
FILLERS_POST = ["", "", "", "", " please", " for me", " quickly", " thanks"]

COUNTRIES = [("France", "Paris"), ("Germany", "Berlin"), ("Italy", "Rome"), ("Spain", "Madrid"), ("Canada", "Ottawa"), ("Australia", "Canberra"),
             ("India", "New Delhi"), ("China", "Beijing"), ("Egypt", "Cairo"), ("Kenya", "Nairobi"), ("Argentina", "Buenos Aires"), ("Norway", "Oslo"),
             ("Sweden", "Stockholm"), ("Portugal", "Lisbon"), ("Greece", "Athens"), ("Turkey", "Ankara"), ("Thailand", "Bangkok"), ("Peru", "Lima"),
             ("Poland", "Warsaw"), ("Ireland", "Dublin"), ("Austria", "Vienna"), ("Cuba", "Havana"), ("Chile", "Santiago"), ("Nepal", "Kathmandu"),
             ("Vietnam", "Hanoi"), ("Morocco", "Rabat"), ("Finland", "Helsinki"), ("Hungary", "Budapest"), ("Colombia", "Bogota"), ("Pakistan", "Islamabad")]
SYMBOLS = [("gold", "Au"), ("silver", "Ag"), ("iron", "Fe"), ("sodium", "Na"), ("oxygen", "O"), ("carbon", "C"), ("helium", "He"), ("potassium", "K"),
           ("copper", "Cu"), ("lead", "Pb"), ("hydrogen", "H"), ("nitrogen", "N"), ("calcium", "Ca"), ("zinc", "Zn")]
FACTS = [
    ("How many continents are there?", "Seven."), ("What is the largest planet in the solar system?", "Jupiter."),
    ("What is the smallest planet in the solar system?", "Mercury."), ("How many days are in a week?", "Seven."),
    ("What is the hardest natural material?", "Diamond."), ("Which gas do plants take in from the air?", "Carbon dioxide."),
    ("Which gas do humans need to breathe?", "Oxygen."), ("How many legs does a spider have?", "Eight."),
    ("How many legs does an insect have?", "Six."), ("What is the longest river in Africa?", "The Nile."),
    ("Which is the tallest mountain on Earth above sea level?", "Mount Everest."), ("What is the currency of Japan?", "The yen."),
    ("What is the currency of the United Kingdom?", "The pound sterling."), ("Who wrote Pride and Prejudice?", "Jane Austen."),
    ("Who wrote Hamlet?", "William Shakespeare."), ("Who developed the theory of relativity?", "Albert Einstein."),
    ("What is the speed of light, roughly?", "About 300,000 kilometres per second."), ("How many players are on a soccer team on the field?", "Eleven."),
    ("What do bees make?", "Honey."), ("What is frozen water called?", "Ice."), ("What is the opposite of 'hot'?", "Cold."),
    ("What is the plural of 'child'?", "Children."), ("What is the past tense of 'go'?", "Went."), ("What is a baby cat called?", "A kitten."),
    ("What is a baby dog called?", "A puppy."), ("Which ocean is the smallest?", "The Arctic Ocean."), ("How many months have 31 days?", "Seven."),
    ("What is the capital of the United States?", "Washington, D.C."), ("Who was the first President of the United States?", "George Washington."),
    ("What is the main language of Mexico?", "Spanish."), ("What is the main language of Egypt?", "Arabic."), ("What is the main language of Germany?", "German."),
    ("How many hours are in a day?", "Twenty-four."), ("How many seconds are in a minute?", "Sixty."), ("How many centimetres are in a metre?", "One hundred."),
    ("How many degrees are in a right angle?", "Ninety."), ("How many sides does a triangle have?", "Three."), ("How many sides does an octagon have?", "Eight."),
    ("What is the largest continent?", "Asia."), ("What is the smallest continent?", "Australia."), ("What organ pumps blood around the body?", "The heart."),
    ("What do cows drink? Water or milk, usually?", "Water. Milk is only for calves."), ("Which planet is closest to the Sun?", "Mercury."),
    ("What force pulls objects toward the Earth?", "Gravity."), ("What is the process plants use to make food from light?", "Photosynthesis."),
    ("What is the chemical formula of table salt?", "NaCl."), ("What is the square root of 81?", "Nine."), ("What is the square root of 144?", "Twelve."),
    ("What shape has four equal sides and four right angles?", "A square."), ("What is the longest bone in the human body?", "The femur."),
    ("What is the boiling point of water in Fahrenheit?", "212 degrees."), ("What colour do you get by mixing red and white?", "Pink."),
    ("What colour do you get by mixing red and yellow?", "Orange."), ("Which season comes after winter?", "Spring."), ("What is the first month of the year?", "January."),
    ("What is the last month of the year?", "December."), ("What is the day before Friday?", "Thursday."), ("What is the day after Saturday?", "Sunday."),
    ("Which animal is known as the king of the jungle?", "The lion."), ("What is the fastest land animal?", "The cheetah."), ("What do pandas mainly eat?", "Bamboo."),
    ("What is the national language of Brazil?", "Portuguese."), ("In which country is the Eiffel Tower?", "France."), ("In which country is the Taj Mahal?", "India."),
    ("What is the capital of Scotland?", "Edinburgh."), ("Who invented the telephone?", "Alexander Graham Bell is usually credited."),
    ("What does CPU stand for?", "Central processing unit."), ("What does RAM stand for?", "Random access memory."), ("What does USB stand for?", "Universal Serial Bus."),
    ("What does Wi-Fi let a device do?", "Connect to a network wirelessly."), ("How many bits are in a byte?", "Eight."), ("What is 1 kilobyte in bytes, roughly?", "About a thousand."),
]
TRANS = {
    "Spanish": [("good morning", "buenos días"), ("thank you very much", "muchas gracias"), ("see you later", "hasta luego"), ("where is the station", "¿dónde está la estación?"),
                ("I am hungry", "tengo hambre"), ("how are you", "¿cómo estás?"), ("my name is Sam", "me llamo Sam"), ("water", "agua"), ("friend", "amigo"), ("good evening", "buenas tardes")],
    "French": [("good night", "bonne nuit"), ("thank you", "merci"), ("see you tomorrow", "à demain"), ("where is the library", "où est la bibliothèque ?"),
               ("I am tired", "je suis fatigué"), ("how are you", "comment allez-vous ?"), ("bread", "pain"), ("friend", "ami"), ("please", "s'il vous plaît"), ("good morning", "bonjour")],
    "German": [("good morning", "guten Morgen"), ("thank you", "danke"), ("see you soon", "bis bald"), ("where is the bathroom", "wo ist die Toilette?"),
               ("I am hungry", "ich habe Hunger"), ("how are you", "wie geht es dir?"), ("water", "Wasser"), ("friend", "Freund"), ("please", "bitte"), ("hello", "hallo")],
    "Italian": [("good morning", "buongiorno"), ("thank you", "grazie"), ("goodbye", "arrivederci"), ("where is the station", "dov'è la stazione?"),
                ("I am hungry", "ho fame"), ("how are you", "come stai?"), ("water", "acqua"), ("friend", "amico"), ("please", "per favore"), ("good night", "buonanotte")],
    "Portuguese": [("good morning", "bom dia"), ("thank you", "obrigado"), ("see you later", "até logo"), ("where is the station", "onde fica a estação?"),
                   ("I am hungry", "estou com fome"), ("how are you", "como vai você?"), ("water", "água"), ("friend", "amigo"), ("hello", "olá"), ("good night", "boa noite")],
    "Hindi": [("hello", "नमस्ते"), ("thank you", "धन्यवाद"), ("water", "पानी"), ("good morning", "सुप्रभात"), ("how are you", "आप कैसे हैं?"),
              ("friend", "दोस्त"), ("please", "कृपया"), ("good night", "शुभ रात्रि"), ("welcome", "स्वागत है"), ("yes", "हाँ")],
}
WORDS = ["necessary", "banana", "computer", "window", "language", "science", "keyboard", "orange", "picture", "yellow", "monitor", "puzzle", "garden", "thunder",
         "bridge", "library", "notebook", "calendar", "mountain", "weather", "season", "button", "folder", "screen"]
BAD_REQ = re.compile(r"\b(poem|story|essay|joke|haiku|lyrics|song|write|script|code|email|letter|recipe)\b", re.I)
SUBJECTIVE = re.compile(r"\b(best|worst|favou?rite|should|opinion|think|better|prefer|appreciate|like)\b", re.I)
BAD_RESP = re.compile(r"(https?://|www\.|\[\d+\]|\n\n)")


def norm(s: str) -> str:
    return re.sub(r"[^a-z0-9]+", " ", s.casefold()).strip()


def uhash(s: str) -> str:
    return hashlib.sha256(norm(s).encode()).hexdigest()


def dress(rng: random.Random, req: str) -> str:
    out = rng.choice(FILLERS_PRE) + (req[0].lower() + req[1:] if rng.random() < 0.5 and req[:2].upper() != req[:2] else req) + rng.choice(FILLERS_POST)
    if rng.random() < 0.3:
        out = out.rstrip("?.!")
    if rng.random() < 0.2:
        out = out.lower()
    return out[0].upper() + out[1:] if rng.random() < 0.5 else out


def row(rng: random.Random, source: str, req: str, ans: str, n: int) -> dict:
    plat = rng.choice(["macos", "windows"])
    front = rng.choice(FRONT_MAC if plat == "macos" else FRONT_WIN)
    rid = hashlib.sha256(f"{source}|{req}|{ans}|{n}".encode()).hexdigest()[:12]
    return {"id": f"nfgen-{rid}", "source": "nightfoll-general", "category": source, "platform": plat, "context": {"frontmost_app": front},
            "messages": [{"role": "user", "content": req}], "tools": "nightfoll", "target": {"kind": "no_tool", "text": ans}}


def gen_arith(rng: random.Random):
    k = rng.randrange(9)
    if k == 0:
        a, b = rng.randint(11, 99), rng.randint(2, 19)
        return rng.choice([f"What is {a} times {b}?", f"What is {a} x {b}?", f"Multiply {a} by {b}."]), f"{a * b}."
    if k == 1:
        a, b = rng.randint(20, 400), rng.randint(11, 300)
        return rng.choice([f"What is {a} plus {b}?", f"Add {a} and {b}.", f"What's {a} + {b}?"]), f"{a + b}."
    if k == 2:
        a = rng.randint(100, 900)
        b = rng.randint(11, a - 1)
        return rng.choice([f"What is {a} minus {b}?", f"Subtract {b} from {a}.", f"What's {a} - {b}?"]), f"{a - b}."
    if k == 3:
        b, q = rng.randint(2, 15), rng.randint(3, 40)
        return rng.choice([f"What is {b * q} divided by {b}?", f"Divide {b * q} by {b}."]), f"{q}."
    if k == 4:
        a = rng.randint(3, 25)
        return rng.choice([f"What is {a} squared?", f"What is {a} times itself?"]), f"{a * a}."
    if k == 5:
        p, n = rng.choice([5, 10, 15, 20, 30, 40, 50, 60, 75]), rng.choice([20, 40, 60, 80, 120, 200, 240, 400])
        return rng.choice([f"What is {p} percent of {n}?", f"What's {p}% of {n}?"]), f"{p * n / 100:g}."
    if k == 6:
        m = rng.randint(2, 9)
        u, f = rng.choice([("hours", 60), ("minutes", 60), ("weeks", 7), ("days", 24)])
        what = {"hours": "minutes", "minutes": "seconds", "weeks": "days", "days": "hours"}[u]
        return f"How many {what} are in {m} {u}?", f"{m * f}."
    if k == 7:
        w = rng.choice(WORDS)
        return rng.choice([f"Spell '{w}' backwards.", f"How many letters are in the word '{w}'?", f"What is the first letter of '{w}'?", f"What is the last letter of '{w}'?"]), None
    a, u = rng.choice([2, 3, 4, 6, 7, 8, 9, 12]), rng.choice([("kilometres", "metres", 1000), ("metres", "centimetres", 100), ("kilograms", "grams", 1000), ("litres", "millilitres", 1000)])
    return f"Convert {a} {u[0]} to {u[1]}.", f"{a * u[2]:,} {u[1]}."


def finish_word_answer(req: str) -> str:
    w = re.search(r"'([a-z]+)'", req).group(1)
    if "backwards" in req:
        return f"{w[::-1]}."
    if "How many letters" in req:
        return f"{len(w)}."
    if "first letter" in req:
        return f"{w[0].upper()}."
    return f"{w[-1].upper()}."


def probe_hashes(probe_dir: str) -> set[str]:
    out: set[str] = set()
    for fn, key in (("offtask.jsonl", "request"), ("arc.jsonl", "question")):
        with open(os.path.join(probe_dir, fn)) as f:
            out |= {uhash(json.loads(l)[key]) for l in f if l.strip()}
    return out


def main(argv=None) -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--exclude", required=True)
    ap.add_argument("--probe", required=True)
    ap.add_argument("--n", type=int, default=3200)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args(argv)
    rng = random.Random(a.seed)
    banned = probe_hashes(os.path.expanduser(a.probe))
    with open(os.path.expanduser(a.exclude)) as f:
        banned |= {l.strip() for l in f if l.strip()}
    share = {"arith": 0.20, "facts": 0.12, "trans": 0.12, "arc": 0.20, "dolly": 0.36}
    want = {k: int(a.n * v) for k, v in share.items()}
    rows: dict[str, list[dict]] = {k: [] for k in share}
    seen: set[str] = set()

    def add(src: str, req: str, ans: str) -> None:
        h = uhash(req)
        if h in banned or h in seen or len(rows[src]) >= want[src] or not ans.strip():
            return
        seen.add(h)
        rows[src].append(row(rng, src, req, ans, len(rows[src])))

    for _ in range(want["arith"] * 6):
        req, ans = gen_arith(rng)
        add("arith", dress(rng, req), ans if ans is not None else finish_word_answer(req))
    pool = [(f"What is the capital of {c}?", f"{cap}.") for c, cap in COUNTRIES] + [(f"What is the chemical symbol for {n}?", f"{s}.") for n, s in SYMBOLS] + FACTS
    for _ in range(want["facts"] * 5):
        q, ans = rng.choice(pool)
        if q.startswith("What is the capital of") and rng.random() < 0.4:
            c = q[len("What is the capital of "):-1]
            q = rng.choice([f"Which city is the capital of {c}?", f"{c} capital?", f"Name the capital of {c}."])
        add("facts", dress(rng, q), ans)
    for _ in range(want["trans"] * 8):
        lang = rng.choice(list(TRANS))
        en, tr = rng.choice(TRANS[lang])
        q = rng.choice([f"Translate '{en}' into {lang}.", f"How do you say '{en}' in {lang}?", f"Say '{en}' in {lang}.", f"What is '{en}' in {lang}?", f"{lang} for '{en}'?"])
        add("trans", dress(rng, q), rng.choice([f"{tr[0].upper() + tr[1:]}.", f"'{tr}'.", f"{lang}: {tr}."]) if not tr.endswith(("?", ".")) else tr)
    import pandas as pd

    arc = []
    for s in ("ARC-Challenge", "ARC-Easy"):
        df = pd.read_parquet(os.path.join(os.path.expanduser(a.src), s, "train-00000-of-00001.parquet"))
        arc += [r for r in df.to_dict("records") if len(r["choices"]["label"]) in (3, 4)]
    rng.shuffle(arc)
    for r in arc:
        labels, texts = list(r["choices"]["label"]), list(r["choices"]["text"])
        if r["answerKey"] not in labels:
            continue
        ans_text = texts[labels.index(r["answerKey"])]
        if rng.random() < 0.5:
            q = r["question"].strip() + "\n" + "\n".join(f"{l}. {t}" for l, t in zip(labels, texts)) + "\nAnswer with the letter of the correct choice only."
            add("arc", q, f"{r['answerKey']}")
        else:
            q = r["question"].strip()
            if len(q) > 220:
                continue
            add("arc", q, f"{ans_text[0].upper() + ans_text[1:]}" + ("" if ans_text.endswith(".") else "."))
    dolly = [json.loads(l) for l in open(os.path.join(os.path.expanduser(a.src), "databricks-dolly-15k.jsonl"))]
    rng.shuffle(dolly)
    for r in dolly:
        if r["category"] not in ("open_qa", "general_qa") or r["context"].strip():
            continue
        q, ans = r["instruction"].strip(), r["response"].strip()
        if not (12 <= len(q) <= 160 and 8 <= len(ans) <= 220) or BAD_REQ.search(q) or SUBJECTIVE.search(q) or BAD_RESP.search(ans) or re.search(r"\b(you|your|my|I)\b", q) and not q.lower().startswith(("what", "who", "how", "why", "which", "when", "where")):
            continue
        if "\n" in ans or ans.count(" ") < 2:
            continue
        add("dolly", dress(rng, q), ans)
    allrows = [r for v in rows.values() for r in v]
    rng.shuffle(allrows)
    for i, r in enumerate(allrows):
        r["split"] = "val" if i % 33 == 0 else "train"
    os.makedirs(os.path.dirname(os.path.expanduser(a.out)), exist_ok=True)
    with open(os.path.expanduser(a.out), "w") as f:
        for r in allrows:
            f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")
    print(json.dumps({"rows": len(allrows), "by_source": dict(Counter(r["category"] for r in allrows)), "wanted": want, "split": dict(Counter(r["split"] for r in allrows))}))


if __name__ == "__main__":
    main()
