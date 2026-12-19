#!/usr/bin/env python3
"""Keep the Kaggle CPU kernel slots (limit: 5 concurrent batch CPU sessions) full with the data jobs.

  nohup python3 infra/kaggle/queue_data.py agentnet0 agentnet1 agentnet2 agentnet3 > ~/nightfoll-data/kaggle/queue.log 2>&1 &
For each queued job: push `nfdata_<job>` through kg.py when a push is accepted (a rejected push means no free slot), then move on.
Finished kernels are listed in the log with their status; collect with `python3 infra/kaggle/kg.py collect nfdata_<job>`.
Runs on the Mac with no window or sound; safe to kill and restart (a job already pushed is skipped via the done file).
"""
from __future__ import annotations

import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
DONE = Path.home() / "nightfoll-data/kaggle/queue.done"


def kg(*a: str) -> subprocess.CompletedProcess:
    return subprocess.run([sys.executable, str(HERE / "kg.py"), *a], capture_output=True, text=True)


def main() -> None:
    queue = sys.argv[1:]
    done = set(DONE.read_text().split()) if DONE.exists() else set()
    for job in [j for j in queue if j not in done]:
        while True:
            r = kg("push", f"nfdata_{job}", "--tag", f"data job {job} (queue)")
            out = r.stdout + r.stderr
            if "successfully pushed" in out:
                print(time.strftime("%F %T"), "pushed", job, flush=True)
                with open(DONE, "a") as f:
                    f.write(job + "\n")
                break
            if "Maximum batch CPU session count" not in out:
                print(time.strftime("%F %T"), "push error for", job, out.strip()[-300:], flush=True)
            time.sleep(300)
    print(time.strftime("%F %T"), "queue empty", flush=True)


if __name__ == "__main__":
    main()
