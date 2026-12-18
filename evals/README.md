# evals

The measuring stick for NightFoll. Every component proves accuracy and speed here.

| Path | What |
|---|---|
| `commands/` | versioned command suite (`suite.v1.jsonl`), generator, alias table, manifest |
| `harness/` | `nf-eval`: scores a planner endpoint (tool names, normalized arguments, full plans, clarify and confirm behaviour, invalid JSON, latency) |
| `trials/` | end-to-end trial tasks, MCP trial runner, human mode |
| `prompts/` | the planner system prompt the suite assumes (`planner.v1.txt`) |
| `reports/` | committed run reports (small: `summary.json` and `report.md`; raw `results.jsonl` stays out of git) |

## Setup

```
python3 -m venv ~/nightfoll-data/venvs/uvtool && ~/nightfoll-data/venvs/uvtool/bin/pip install uv
~/nightfoll-data/venvs/uvtool/bin/uv venv ~/nightfoll-data/venvs/evals
VIRTUAL_ENV=~/nightfoll-data/venvs/evals ~/nightfoll-data/venvs/uvtool/bin/uv pip install -e 'evals[dev]'
```

## Score a planner

```
source ~/nightfoll-data/venvs/evals/bin/activate
nf-eval --base-url http://HOST:PORT/v1 --model NAME --chat-template-kwargs '{"enable_thinking": false}' \
        --split dev --platform macos --concurrency 4 --run-name qwen35-4b-dev
nf-eval --mock noisy --split dev --limit 100 --out-dir /tmp/mock     # no endpoint needed
```

Runs resume from `results.jsonl` in the output directory; rerun the same command after an interruption. The sealed `test` split needs `--confirm-test` and is for release numbers only. Tests: `cd evals && pytest -q`.
