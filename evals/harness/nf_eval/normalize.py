"""Argument normalization used before comparing a predicted call with the expected one."""

import json
import re
from pathlib import Path
from urllib.parse import parse_qs, urlparse

from .spec import ALIASES_PATH

APP_KEYS = {"app", "browser"}
SYNONYMS = {
    "wi-fi": "wifi", "wi fi": "wifi", "wireless": "wifi",
    "dnd": "do_not_disturb", "do not disturb": "do_not_disturb", "donotdisturb": "do_not_disturb",
    "airplane": "airplane_mode", "airplane mode": "airplane_mode", "flight mode": "airplane_mode",
}
KEY_ALIASES = {
    "command": "cmd", "meta": "cmd", "super": "cmd", "win": "cmd", "control": "ctrl", "option": "alt", "opt": "alt",
    "escape": "esc", "return": "enter", "spacebar": "space", "arrowdown": "down", "arrowup": "up",
    "arrowleft": "left", "arrowright": "right", "del": "delete",
}
MODIFIERS = ["cmd", "ctrl", "alt", "shift"]
# spec 0.3.0 `modifiers` argument: win and super are the same key as cmd on macOS and as the Windows key
# elsewhere, so they compare as `win`; option is alt.
MODIFIER_ARG_ALIASES = {"command": "cmd", "control": "ctrl", "option": "alt", "opt": "alt", "super": "win", "windows": "win", "meta": "cmd"}
# Arguments whose omitted value means zero although the spec lists no `default`: ui_scroll with no dx scrolls
# only vertically, and an absent hold_ms is no hold. A model that writes the zero out (`dx: 0`) calls the same
# thing, so an explicit zero compares equal to an omitted argument.
ZERO_MEANS_OMITTED = {("ui_scroll", "dx"), ("ui_scroll", "dy")}
ZERO_MEANS_OMITTED_ANY_TOOL = {"hold_ms"}
_alias_map = None


def _clean(s):
    s = s.lower().strip().replace("’", "'")
    s = re.sub(r"[^\w\s+\-.'#]", " ", s)
    return " ".join(s.split())


def alias_map():
    global _alias_map
    if _alias_map is None:
        _alias_map = {}
        data = json.loads(Path(ALIASES_PATH).read_text()) if Path(ALIASES_PATH).exists() else {}
        for canon, variants in data.items():
            c = _clean(canon)
            _alias_map[c] = c
            for v in variants:
                _alias_map[_clean(v)] = c
    return _alias_map


def canon_name(value):
    """Map a spoken or canonical application name to its canonical lowercase form."""
    s = _clean(str(value))
    m = alias_map()
    if s in m:
        return m[s]
    t = re.sub(r"^the ", "", s)
    t = re.sub(r" (app|application|browser)$", "", t)
    return m.get(t, m.get(s.removeprefix("the "), t))


def norm_url(value):
    s = str(value).strip()
    if not s:
        return s
    if not re.match(r"^[a-z]+://", s, re.I):
        s = "https://" + s
    u = urlparse(s)
    host = u.netloc.lower()
    if host.startswith("www."):
        host = host[4:]
    path = u.path.rstrip("/")
    if host == "google.com" and path == "/search":
        q = parse_qs(u.query).get("q", [""])[0]
        return "https://google.com/search?q=" + "+".join(q.lower().split())
    out = f"https://{host}{path}"
    if u.query:
        out += "?" + u.query
    return out


def norm_chord(value):
    parts = [p for p in re.split(r"[+\s-]+", str(value).lower().strip()) if p]
    parts = [KEY_ALIASES.get(p, p) for p in parts]
    mods = [m for m in MODIFIERS if m in parts]
    rest = [p for p in parts if p not in MODIFIERS]
    return "+".join(mods + rest)


def norm_path(value):
    s = str(value).strip()
    s = re.sub(r"^/Users/[^/]+/", "~/", s)
    s = re.sub(r"^C:\\Users\\[^\\]+\\", "~/", s, flags=re.I).replace("\\", "/")
    return s.rstrip("/") if len(s) > 1 else s


def norm_int(value):
    if isinstance(value, bool):
        return value
    if isinstance(value, (int, float)):
        return int(value) if float(value).is_integer() else value
    if isinstance(value, str):
        m = re.fullmatch(r"\s*([+-]?\d+(?:\.0+)?)\s*%?\s*", value)
        if m:
            return int(float(m.group(1)))
    return value


def norm_bool(value):
    if isinstance(value, str):
        v = value.strip().lower()
        if v in ("true", "yes", "on", "1"):
            return True
        if v in ("false", "no", "off", "0"):
            return False
    return value


def norm_args(tool, args, schema):
    """Return a canonical dict for comparison. Drops None and values equal to the schema default."""
    props = (schema or {}).get("properties", {})
    out = {}
    for k, v in (args or {}).items():
        if v is None:
            continue
        ty = props.get(k, {}).get("type")
        if ty == "array":
            if k == "modifiers" and isinstance(v, list):
                v = sorted({MODIFIER_ARG_ALIASES.get(_clean(str(m)), _clean(str(m))) for m in v})
                if not v:
                    continue
            elif k == "path" and isinstance(v, list):
                v = [{kk: norm_int(vv) for kk, vv in sorted(pt.items())} if isinstance(pt, dict) else pt for pt in v]
                if not v:
                    continue
            out[k] = v
            continue
        if ty == "integer" or ty == "number":
            v = norm_int(v)
        elif ty == "boolean":
            v = norm_bool(v)
        elif ty == "string" and isinstance(v, (str, int, float)):
            v = str(v)
            if k in APP_KEYS or k == "device":
                v = canon_name(v)
            elif k == "url":
                v = norm_url(v)
            elif k == "chord":
                v = norm_chord(v)
            elif k == "path":
                v = norm_path(v)
            elif k == "feature":
                v = _clean(v)
                v = SYNONYMS.get(v, v.replace(" ", "_"))
            elif k == "pane":
                v = _clean(v)
                v = SYNONYMS.get(v, v.replace(" ", "_").replace("-", "_"))
            elif k in ("display",):
                v = _clean(v)
            else:
                v = _clean(v)
        d = props.get(k, {}).get("default")
        if d is not None and v == d:
            continue
        if (tool, k) in ZERO_MEANS_OMITTED or k in ZERO_MEANS_OMITTED_ANY_TOOL:
            if isinstance(v, (int, float)) and not isinstance(v, bool) and v == 0:
                continue
        out[k] = v
    return out
