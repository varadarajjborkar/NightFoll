"""nf-eval command line."""

import argparse
import datetime
import json
import sys
import time
from pathlib import Path

from . import __version__
from .client import Endpoint
from .report import markdown, summarize
from .runner import run, select_rows
from .spec import PROMPT_PATH, load_suite

ROOT = Path(__file__).resolve().parents[3]


def parse_args(argv):
    p = argparse.ArgumentParser(prog="nf-eval", description="Score a planner endpoint on the NightFoll command suite.")
    p.add_argument("--base-url", help="OpenAI-compatible base URL, e.g. http://host:8080/v1")
    p.add_argument("--model", default="default", help="model id sent in the request")
    p.add_argument("--api-key", default="none")
    p.add_argument("--chat-template-kwargs", default=None, help='JSON, e.g. \'{"enable_thinking": false}\'')
    p.add_argument("--extra-body", default=None, help="JSON merged into the request body")
    p.add_argument("--split", choices=["dev", "test", "all"], default="dev", help="test is sealed: use it only for release numbers")
    p.add_argument("--platform", choices=["macos", "windows"], default="macos")
    p.add_argument("--domain", action="append", help="restrict to a domain (repeatable)")
    p.add_argument("--tag", action="append", help="restrict to rows carrying any of these tags")
    p.add_argument("--limit", type=int)
    p.add_argument("--concurrency", type=int, default=1)
    p.add_argument("--max-tokens", type=int, default=512)
    p.add_argument("--temperature", type=float, default=0.0)
    p.add_argument("--timeout", type=float, default=120.0)
    p.add_argument("--prompt", default=str(PROMPT_PATH))
    p.add_argument("--suite", default=None)
    p.add_argument("--run-name", default=None)
    p.add_argument("--out-dir", default=None, help="default evals/reports/<run-name>")
    p.add_argument("--no-resume", action="store_true")
    p.add_argument("--mock", choices=["oracle", "noisy", "garbage"], help="start a local mock server and score against it")
    p.add_argument("--mock-error-rate", type=float, default=0.2)
    p.add_argument("--confirm-test", action="store_true", help="acknowledge that you are running the sealed test split")
    p.add_argument("--version", action="version", version=__version__)
    return p.parse_args(argv)


def main(argv=None):
    a = parse_args(argv if argv is not None else sys.argv[1:])
    if a.split in ("test", "all") and not a.confirm_test and not a.mock:
        print("The test split is sealed. Pass --confirm-test to run it (release numbers only).", file=sys.stderr)
        return 2
    srv = None
    base = a.base_url
    if a.mock:
        from .mock import serve_in_thread
        srv, base = serve_in_thread(mode=a.mock, error_rate=a.mock_error_rate)
    if not base:
        print("--base-url or --mock is required", file=sys.stderr)
        return 2
    suite = load_suite(a.suite) if a.suite else load_suite()
    rows = select_rows(suite, a.split, a.platform, domains=a.domain, limit=a.limit, tags=a.tag)
    name = a.run_name or f"{a.model.replace('/', '_')}-{a.split}-{a.platform}-{datetime.date.today().isoformat()}"
    out_dir = Path(a.out_dir) if a.out_dir else ROOT / "evals" / "reports" / name
    kw = json.loads(a.chat_template_kwargs) if a.chat_template_kwargs else None
    ep = Endpoint(base, a.model, a.api_key, kw, json.loads(a.extra_body) if a.extra_body else None, a.temperature, a.max_tokens, a.timeout)
    print(f"{len(rows)} cases, split={a.split}, platform={a.platform}, concurrency={a.concurrency}, out={out_dir}", flush=True)
    res, wall = run(rows, ep, a.platform, out_dir, a.concurrency, not a.no_resume, a.prompt)
    ep.close()
    if srv:
        srv.shutdown()
    meta = {"run_name": name, "model": a.model, "base_url": "mock" if a.mock else base, "platform": a.platform, "split": a.split,
            "suite_version": rows[0]["provenance"]["suite_version"] if rows else "", "chat_template_kwargs": kw, "concurrency": a.concurrency,
            "date": datetime.datetime.now().isoformat(timespec="seconds"), "wall_seconds": round(wall, 1), "harness_version": __version__}
    tags = {r["id"]: r["tags"] for r in rows}
    summary = summarize(res, meta, tags)
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=1, sort_keys=True) + "\n")
    (out_dir / "report.md").write_text(markdown(summary, res))
    o = summary["overall"]
    print(f"plan_exact={o['plan_exact_pct']}% name_acc={o['tool_name_acc_pct']}% clarify={o['clarify_acc_pct']}% "
          f"wrong_action={o['wrong_action_pct']}% invalid_json={o['invalid_json_pct']}% p50={o['latency_p50_s']}s p95={o['latency_p95_s']}s")
    print(f"report: {out_dir / 'report.md'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
