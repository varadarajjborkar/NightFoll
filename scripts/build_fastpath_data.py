#!/usr/bin/env python3
"""Build the vendored data files of nf-fastpath from upstream downloads.

  build_fastpath_data.py --psl public_suffix_list.dat --tranco top-1m.csv --tranco-date YYYY-MM-DD

Writes agent/crates/nf-fastpath/data/:
  psl_icann.txt   the ICANN section of the Public Suffix List, rules only (MPL 2.0)
  sites.tsv       label, domain, rank, dict flag: the top Tranco domains (CC BY-NC 4.0), best rank per label
  DATA.md         sources, dates, licences and checksums

The dict flag is 1 when the label is an ordinary English word in /usr/share/dict/words
(for example "door", "apple", also with an s, ed or ing ending); the runtime then asks for a much better rank before it
treats the word as a site name.
"""
import argparse, hashlib, re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "agent" / "crates" / "nf-fastpath" / "data"
TOP = 30000


def sha(p):
    return hashlib.sha256(Path(p).read_bytes()).hexdigest()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--psl", required=True)
    ap.add_argument("--tranco", required=True)
    ap.add_argument("--tranco-date", required=True)
    ap.add_argument("--words", default="/usr/share/dict/words")
    a = ap.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)

    psl_text = Path(a.psl).read_text()
    version = re.search(r"// VERSION: (\S+)", psl_text).group(1)
    commit = re.search(r"// COMMIT: (\S+)", psl_text).group(1)
    icann = psl_text.split("// ===BEGIN ICANN DOMAINS===")[1].split("// ===END ICANN DOMAINS===")[0]
    rules = []
    for line in icann.splitlines():
        line = line.strip()
        if not line or line.startswith("//"):
            continue
        rule = line.split()[0]
        if rule.isascii():
            rules.append(rule)
    (OUT / "psl_icann.txt").write_text("\n".join(rules) + "\n")

    suffixes = set(r.lstrip("*!").lstrip(".") for r in rules)
    words = set()
    if Path(a.words).exists():
        words = {w.strip().lower() for w in Path(a.words).read_text(errors="ignore").splitlines() if w.strip().isalpha()}
    best = {}
    for line in Path(a.tranco).read_text().splitlines()[:TOP]:
        rank, dom = line.split(",")
        dom = dom.strip().lower()
        parts = dom.split(".")
        # label = everything left of the longest public suffix
        label = None
        for i in range(1, len(parts)):
            if ".".join(parts[i:]) in suffixes:
                label = ".".join(parts[:i])
                break
        if not label or "." in label or not re.fullmatch(r"[a-z0-9-]{3,30}", label) or label.startswith("-"):
            continue
        if label not in best:
            best[label] = (dom, int(rank))
    def is_word(l):
        stems = [l]
        for suf, add in (("s", ""), ("es", ""), ("ed", ""), ("ed", "e"), ("ing", ""), ("ing", "e"), ("er", ""), ("ers", ""), ("ly", ""), ("ies", "y")):
            if l.endswith(suf) and len(l) - len(suf) >= 3:
                stems.append(l[: -len(suf)] + add)
        return any(x in words for x in stems)

    rows = sorted((l, d, r, int(is_word(l))) for l, (d, r) in best.items())
    (OUT / "sites.tsv").write_text("".join(f"{l}\t{d}\t{r}\t{w}\n" for l, d, r, w in rows))

    (OUT / "DATA.md").write_text(f"""# Vendored data of nf-fastpath

Built by `scripts/build_fastpath_data.py`. Do not edit by hand.

## psl_icann.txt

- Source: Public Suffix List, https://publicsuffix.org/list/public_suffix_list.dat
- Version {version}, commit {commit}, SHA-256 of the downloaded file {sha(a.psl)}
- Licence: Mozilla Public License 2.0 (https://mozilla.org/MPL/2.0/). The file is the ICANN section of the list with comments removed and non-ASCII rules dropped; it stays under the MPL 2.0 and no other file in this directory is derived from it.

## sites.tsv

- Source: Tranco list, https://tranco-list.eu (daily top 1M), downloaded 2026-12-19, list of {a.tranco_date}; SHA-256 of top-1m.csv {sha(a.tranco)}
- Use: the top {TOP} registrable domains, reduced to one row per brand label (best rank wins): `label`, `domain`, `rank`, `dict`.
- Licence: Tranco is released under CC BY-NC 4.0 (non-commercial; the project is experimental). Cite: Le Pochat et al., "Tranco: A Research-Oriented Top Sites Ranking Hardened Against Manipulation", NDSS 2019.
- `dict` is 1 when the label is an English word in /usr/share/dict/words.
- The data is only used offline for brand to domain matching; nothing leaves the machine.

## brands.tsv

Hand-written spoken service names that are not a bare brand label (google calendar, gmail). No third-party data.
""")
    print(len(rules), "psl rules;", len(rows), "site labels; version", version)


if __name__ == "__main__":
    main()
