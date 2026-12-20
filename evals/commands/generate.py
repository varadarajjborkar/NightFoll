#!/usr/bin/env python3
"""Deterministic generator for the NightFoll command suite.

Run:  python3 evals/commands/generate.py
Writes: suite.v1.jsonl, aliases.json, MANIFEST.json (in this directory).
The same source always produces byte-identical output. No network, no model calls.
"""

import hashlib
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import families as F  # noqa: E402
import handwritten as H  # noqa: E402
import lexicon as L  # noqa: E402
from engine import Ctx, assign_splits, finalize, make_rng  # noqa: E402

VERSION = "1.5.0"
SPEC = json.loads((HERE.parent.parent / "spec" / "versions" / "tools.0.3.2.json").read_text())
RISK = {t["name"]: t["risk"] for t in SPEC["tools"]}
SCHEMAS = {t["name"]: t["input_schema"] for t in SPEC["tools"]}
SPEC_VERSION = SPEC["version"]


# Families whose expectations changed with spec 0.2.0 (all dev). Rows of these carry suite_version
# 1.1.0, rows of families added for spec 0.2.0 or 0.3.0 carry the version that added them (new_fams
# maps family to version); every other row keeps its 1.0.0 provenance byte for byte.
REVISED = {"browser.tab_relative", "hand.query_state.a"}


def row_version(family, new_fams):
    if family in new_fams:
        return new_fams[family]
    return "1.1.0" if family in REVISED else "1.0.0"


def norm_text(t):
    return " ".join("".join(c for c in t.lower() if c.isalnum() or c in " %").split())


def validate_call(call):
    name, args = call["tool"], call["args"]
    assert name in SCHEMAS, f"unknown tool {name}"
    sch = SCHEMAS[name]
    props = sch.get("properties", {})
    for k, v in args.items():
        assert k in props, f"{name}: unknown arg {k}"
        p = props[k]
        ty = p.get("type")
        if ty == "integer":
            assert isinstance(v, int) and not isinstance(v, bool), f"{name}.{k} must be int"
            if "minimum" in p:
                assert v >= p["minimum"], f"{name}.{k} below min"
            if "maximum" in p:
                assert v <= p["maximum"], f"{name}.{k} above max"
        elif ty == "number":
            assert isinstance(v, (int, float)) and not isinstance(v, bool), f"{name}.{k} must be a number"
        elif ty == "boolean":
            assert isinstance(v, bool)
        elif ty == "string":
            assert isinstance(v, str)
            if "enum" in p:
                assert v in p["enum"], f"{name}.{k}={v} not in enum"
        elif ty == "array":
            assert isinstance(v, list), f"{name}.{k} must be a list"
            assert len(v) <= p.get("maxItems", len(v)), f"{name}.{k} has too many items"
            items = p.get("items", {})
            for it in v:
                if items.get("type") == "string":
                    assert isinstance(it, str) and it in items.get("enum", [it]), f"{name}.{k} item {it}"
                elif items.get("type") == "object":
                    assert isinstance(it, dict) and set(it) <= set(items["properties"]), f"{name}.{k} item {it}"
                    for rk in items.get("required", []):
                        assert rk in it, f"{name}.{k} item lacks {rk}"
    for r in sch.get("required", []):
        assert r in args, f"{name}: missing required {r}"


def build_row(family, domain, platform, text, calls, ctx, opts, idx):
    suffix = {"any": "", "macos": "m", "windows": "w"}[platform]
    expect = opts.get("expect", "call")
    for c in calls:
        validate_call(c)
    risk = "confirm" if any(RISK[c["tool"]] == "confirm" for c in calls) else "safe"
    tags = sorted(ctx.tags if ctx else set(opts.get("tags", [])))
    if opts.get("tags") and ctx:
        tags = sorted(set(tags) | set(opts["tags"]))
    if expect == "clarify":
        assert not calls
    else:
        assert calls
    if len(calls) > 1 and "multi_step" not in tags:
        tags = sorted(set(tags) | {"multi_step"})
    if risk == "confirm" and "danger" not in tags:
        tags = sorted(set(tags) | {"danger"})
    row = {
        "id": f"{family}-{suffix}{idx:03d}",
        "family": family,
        "domain": domain,
        "platform": platform,
        "text": text,
        "context": (ctx.context if ctx else opts.get("context", {})),
        "expect": expect,
        "calls": calls,
        "unordered": bool(opts.get("unordered", False)) if len(calls) > 1 else False,
        "risk": risk,
        "tags": tags,
    }
    if expect == "clarify":
        row["clarify_kind"] = opts["sub"]
    return row


def hand_halves(name, items):
    """Hand groups of 8 or more rows are cut into two families (first and second half)."""
    if len(items) < 8:
        return [(name, items)]
    cut = (len(items) + 1) // 2
    return [(name + ".a", items[:cut]), (name + ".b", items[cut:])]


def plan():
    """Return list of (family, domain, platform, n, fn) units."""
    units = []
    for f in F.REGISTRY:
        if f["platform"] == "each":
            for plat, n in (("macos", (f["n"] + 1) // 2), ("windows", f["n"] // 2)):
                units.append((f["name"], f["domain"], plat, n, f["fn"], f["dev_only"]))
        else:
            units.append((f["name"], f["domain"], f["platform"], f["n"], f["fn"], f["dev_only"]))
    return units


def main():
    units = plan()
    fam_rows = {}
    for name, domain, plat, n, _, _dev in units:
        d, tot = fam_rows.get(name, (domain, 0))
        fam_rows[name] = (domain, tot + n)
    for name, (domain, rows) in H.GROUPS.items():
        for half, part in hand_halves(name, rows):
            fam_rows[half] = (domain, len(part))
    # families added after 1.0.0 are dev only and must not shift the 1.0.0 split assignment
    new_fams = {u[0]: ("1.1.0" if u[5] is True else u[5]) for u in units if u[5]}
    new_fams.update({h: ver for n, ver in H.NEW_GROUPS.items() for h, _ in hand_halves(n, H.GROUPS[n][1])})
    forced = {"hand.user_trials.b", "hand.danger_route.b", "hand.context.b", "hand.query_state.b"}
    splits = assign_splits({f: v for f, v in fam_rows.items() if f not in forced and f not in new_fams}, 0.165)
    for f in forced:
        splits[f] = "test"
    for f in new_fams:
        splits[f] = "dev"


    rows, seen = [], {}
    # hand-written first so templates cannot steal their text
    hand = [(half, domain, part) for name, (domain, items) in sorted(H.GROUPS.items())
            for half, part in hand_halves(name, items)]
    for name, domain, items in hand:
        for i, (text, calls, opts) in enumerate(items):
            plat = opts.get("platform", "any")
            r = build_row(name, domain, plat, text, calls, None, opts, i)
            key = norm_text(text)
            assert key not in seen, f"duplicate handwritten text {text}"
            seen[key] = name
            r["split"] = splits[name]
            r["provenance"] = {"method": "hand", "generator": "evals/commands/handwritten.py", "family": name, "suite_version": row_version(name, new_fams)}
            rows.append(r)

    skipped = {}
    for name, domain, plat, n, fn, _dev in units:
        split = splits[name]
        made, attempt = 0, 0
        while made < n and attempt < n * 80:
            rng = make_rng(name + "/" + plat, made, attempt)
            attempt += 1
            ctx = Ctx(rng, split, plat)
            res = fn(ctx)
            if res is None:
                continue
            text, calls = res[0], res[1]
            opts = res[2] if len(res) > 2 else {}
            text = finalize(ctx, text, opts.get("allow_filler", True))
            key = norm_text(text)
            if key in seen:
                continue
            seen[key] = name
            idx = made
            r = build_row(name, domain, plat, text, calls, ctx, opts, idx)
            r["split"] = split
            r["provenance"] = {"method": "template", "generator": "evals/commands/families.py", "family": name,
                               "seed": f"{name}/{plat}:{made}:{attempt - 1}", "suite_version": row_version(name, new_fams)}
            rows.append(r)
            made += 1
        if made < n:
            skipped[name + "/" + plat] = n - made

    rows.sort(key=lambda r: (r["domain"], r["family"], r["id"]))
    ids = [r["id"] for r in rows]
    assert len(ids) == len(set(ids)), "id collision"

    with open(HERE / "suite.v1.jsonl", "w") as fh:
        for r in rows:
            fh.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")

    aliases = {}
    for canon, (_, spoken, asr) in L.APPS.items():
        aliases[canon] = sorted(set([canon.lower()] + spoken + asr))
    for canon, (_, spoken, asr) in L.BROWSERS.items():
        aliases.setdefault(canon, [canon.lower()])
        aliases[canon] = sorted(set(aliases[canon] + spoken + asr))
    for canon, spoken in L.DEVICES:
        aliases[canon] = sorted(set([canon.lower()] + spoken))
    (HERE / "aliases.json").write_text(json.dumps(aliases, indent=1, sort_keys=True, ensure_ascii=False) + "\n")

    def count(key, rs):
        out = {}
        for r in rs:
            out[r[key]] = out.get(r[key], 0) + 1
        return dict(sorted(out.items()))

    tools_used = {}
    for r in rows:
        for c in r["calls"]:
            tools_used[c["tool"]] = tools_used.get(c["tool"], 0) + 1
    manifest = {
        "suite_version": VERSION,
        "spec_version": SPEC_VERSION,
        "rows": len(rows),
        "test_split_sha256": hashlib.sha256("".join(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n" for r in rows if r["split"] == "test").encode()).hexdigest(),
        "split_rows": count("split", rows),
        "split_families": {s: sum(1 for f, sp in splits.items() if sp == s) for s in ("dev", "test")},
        "domain_rows": count("domain", rows),
        "domain_by_split": {s: count("domain", [r for r in rows if r["split"] == s]) for s in ("dev", "test")},
        "platform_rows": count("platform", rows),
        "expect_rows": count("expect", rows),
        "tools_covered": dict(sorted(tools_used.items())),
        "tools_uncovered": sorted(set(SCHEMAS) - set(tools_used)),
        "multi_step_rows": sum(1 for r in rows if len(r["calls"]) > 1),
        "tag_rows": count_tags(rows),
        "skipped_for_uniqueness": skipped,
    }
    (HERE / "MANIFEST.json").write_text(json.dumps(manifest, indent=1, ensure_ascii=False) + "\n")
    print(json.dumps({k: manifest[k] for k in ("rows", "split_rows", "expect_rows", "platform_rows", "tools_uncovered", "skipped_for_uniqueness")}, indent=1))


def count_tags(rows):
    out = {}
    for r in rows:
        for t in r["tags"]:
            out[t] = out.get(t, 0) + 1
    return dict(sorted(out.items()))


if __name__ == "__main__":
    main()
