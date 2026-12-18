"""Deterministic generator engine: contexts, spoken-style noise, split assignment."""

import hashlib
import random

import lexicon as L

SEED = "nightfoll-commands-v1"

FILLER_PREFIX = [
    "uh", "um", "please", "can you", "could you", "could you please", "hey", "okay", "okay so", "so",
    "just", "kindly", "hey nightfoll", "nightfoll", "i want you to", "i need you to", "would you", "i would like you to",
]
FILLER_SUFFIX = ["please", "now", "for me", "quickly", "right now", "thanks", "if you can", "once", "ok", "then"]

# ASR style word garbles: applied rarely and only where the intended meaning stays recoverable.
ASR_WORDS = {
    "wifi": ["why fi", "wi fi", "wife i"],
    "bluetooth": ["blue tooth"],
    "volume": ["volum"],
    "screenshot": ["screen shot"],
    "percent": ["per cent"],
    "settings": ["setting"],
    "brightness": ["brightnes"],
    "decrease": ["the crease"],
    "increase": ["in crease"],
    "keyboard": ["key board"],
}


class Ctx:
    def __init__(self, rng, split, platform):
        self.rng = rng
        self.split = split
        self.platform = platform  # 'any' | 'macos' | 'windows'
        self.tags = set()
        self.context = {}

    def pick(self, seq):
        return self.rng.choice(list(seq))

    def chance(self, p):
        return self.rng.random() < p

    def tag(self, *t):
        self.tags.update(t)

    def pick_val(self, items, key=None):
        """Choose from items; dev rows never use held-out values, test rows prefer them."""
        items = list(items)
        key = key or (lambda x: x if isinstance(x, str) else x[0])
        held = [x for x in items if L.heldout(key(x))]
        free = [x for x in items if not L.heldout(key(x))]
        if not held or not free:
            return self.rng.choice(items)
        if self.split == "test":
            return self.rng.choice(held) if self.chance(0.6) else self.rng.choice(items)
        return self.rng.choice(free)

    # --- apps ---------------------------------------------------------
    def app(self, platform=None, exclude=()):
        plat = platform or self.platform
        pool = [a for a in L.apps_for(plat) if a not in exclude]
        canon = self.pick_val(pool)
        return canon, self.say_app(canon)

    def say_app(self, canon):
        _, spoken, asr = L.APPS[canon]
        if asr and self.chance(0.12):
            self.tag("asr_error")
            return self.pick(asr)
        return self.pick(spoken)

    def two_apps(self, platform=None):
        a = self.app(platform)
        b = self.app(platform, exclude=(a[0],))
        return a, b

    def browser(self, platform=None):
        plat = platform or self.platform
        allowed = {"any": ("both",), "macos": ("both", "macos"), "windows": ("both", "windows")}[plat]
        pool = [b for b, (p, _, _) in L.BROWSERS.items() if p in allowed]
        canon = self.pick_val(pool)
        _, spoken, asr = L.BROWSERS[canon]
        if asr and self.chance(0.12):
            self.tag("asr_error")
            return canon, self.pick(asr)
        return canon, self.pick(spoken)

    # --- numbers ------------------------------------------------------
    def pct(self, lo=5, hi=95, step=5):
        return self.rng.randrange(lo, hi + 1, step)

    def say_num(self, n, words_p=0.3):
        if 0 <= n <= 100 and self.chance(words_p):
            self.tag("number_words")
            return L.num_words(n)
        return str(n)

    def ordinal(self, n):
        return L.ORDINALS[n]


def C(tool, **args):
    return {"tool": tool, "args": args}


def _garble(ctx, text):
    words = text.split()
    cands = [i for i, w in enumerate(words) if w in ASR_WORDS]
    if cands and ctx.chance(0.10):
        i = ctx.pick(cands)
        words[i] = ctx.pick(ASR_WORDS[words[i]])
        ctx.tag("asr_error")
    return " ".join(words)


def finalize(ctx, text, allow_filler=True):
    """Apply fillers, ASR-style garbles and casing. Input is a clean lowercase phrase."""
    text = _garble(ctx, text)
    if allow_filler and ctx.chance(0.25):
        ctx.tag("filler")
        if ctx.chance(0.6):
            text = ctx.pick(FILLER_PREFIX) + " " + text
        else:
            text = text + " " + ctx.pick(FILLER_SUFFIX)
        if ctx.chance(0.15):
            text = "uh " + text
    if ctx.chance(0.65):
        return text.lower()
    # recogniser with punctuation and sentence case
    t = text[:1].upper() + text[1:]
    return t + ("?" if text.startswith(("can you", "could you", "would you")) else ".")


def sha(s):
    return hashlib.sha256(s.encode()).hexdigest()


def assign_splits(fams, test_share=0.2):
    """fams: {family: (domain, n_rows)}. Whole families go to test; stratified per domain."""
    by_domain = {}
    for f, (d, n) in fams.items():
        by_domain.setdefault(d, []).append((f, n))
    out = {}
    for d, items in by_domain.items():
        total = sum(n for _, n in items)
        target = test_share * total
        items.sort(key=lambda x: sha("nf-split-v1:" + x[0]))
        acc = 0
        for f, n in items:
            # take the family if it brings us closer to the target
            if abs(acc + n - target) < abs(acc - target):
                out[f] = "test"
                acc += n
            else:
                out[f] = "dev"
    return out


def make_rng(family, i, attempt):
    return random.Random(f"{SEED}:{family}:{i}:{attempt}")
