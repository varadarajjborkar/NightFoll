"""Run the suite against an endpoint, with concurrency and resume."""

import json
import threading
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

from .client import Endpoint, parse_message
from .score import score_case
from .spec import PROMPT_PATH, load_spec, openai_tools, tool_index

PLATFORM_NAME = {"macos": "macOS", "windows": "Windows"}


def build_messages(row, platform, prompt_template):
    ctx = {"platform": platform}
    ctx.update(row.get("context") or {})
    system = prompt_template.format(platform_name=PLATFORM_NAME[platform], context=json.dumps(ctx, sort_keys=True))
    return [{"role": "system", "content": system}, {"role": "user", "content": row["text"]}]


def select_rows(rows, split, platform, domains=None, limit=None, ids=None, tags=None):
    out = []
    for r in rows:
        if split != "all" and r["split"] != split:
            continue
        if r["platform"] not in ("any", platform):
            continue
        if domains and r["domain"] not in domains:
            continue
        if ids and r["id"] not in ids:
            continue
        if tags and not set(tags) & set(r["tags"]):
            continue
        out.append(r)
    return out[:limit] if limit else out


def run(rows, endpoint: Endpoint, platform, out_dir, concurrency=1, resume=True, prompt_path=PROMPT_PATH, progress=True):
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    spec = load_spec()
    schemas = {t["name"]: t["input_schema"] for t in spec["tools"]}
    risk = {t["name"]: t["risk"] for t in spec["tools"]}
    tools = openai_tools(spec, platform)
    template = Path(prompt_path).read_text()
    res_path = out_dir / "results.jsonl"
    done = {}
    if resume and res_path.exists():
        for line in res_path.read_text().splitlines():
            if line.strip():
                d = json.loads(line)
                if not d.get("error"):
                    done[d["id"]] = d
    elif res_path.exists():
        res_path.unlink()
    # rewrite the file with only the good, finished rows so failed requests are retried
    with open(res_path, "w") as fh:
        for d in done.values():
            fh.write(json.dumps(d, sort_keys=True) + "\n")
    todo = [r for r in rows if r["id"] not in done]
    lock = threading.Lock()
    fh = open(res_path, "a")
    n_done = [0]
    t_start = time.perf_counter()

    def work(row):
        msgs = build_messages(row, platform, template)
        resp, dt, err = endpoint.chat(msgs, tools)
        if resp is None:
            calls, bad, content, toks = [], False, "", None
        else:
            try:
                calls, bad, content, toks = parse_message(resp)
            except (KeyError, IndexError, TypeError) as e:
                calls, bad, content, toks, err = [], False, "", None, f"bad response shape: {e}"
        sc = score_case(row, calls, schemas, risk, invalid_json=bad, error=err)
        d = {"id": row["id"], "split": row["split"], "domain": row["domain"], "family": row["family"], "platform": row["platform"],
             "text": row["text"], "expected": row["calls"], "expect": row["expect"], "predicted": calls, "reply": content[:300],
             "latency_s": round(dt, 4), "completion_tokens": toks, **sc}
        with lock:
            fh.write(json.dumps(d, sort_keys=True) + "\n")
            fh.flush()
            n_done[0] += 1
            if progress and (n_done[0] % 25 == 0 or n_done[0] == len(todo)):
                el = time.perf_counter() - t_start
                print(f"  {n_done[0]}/{len(todo)} done in {el:.0f}s", flush=True)
        return d

    new = []
    try:
        if concurrency <= 1:
            for r in todo:
                new.append(work(r))
        else:
            with ThreadPoolExecutor(max_workers=concurrency) as ex:
                for f in as_completed([ex.submit(work, r) for r in todo]):
                    new.append(f.result())
    finally:
        fh.close()
    wanted = {r["id"] for r in rows}
    allres = {**done, **{d["id"]: d for d in new}}
    return [allres[r["id"]] for r in rows if r["id"] in allres and r["id"] in wanted], time.perf_counter() - t_start
