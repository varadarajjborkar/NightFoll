"""Count the tokens of the OS terms section with the planner's tokenizer.

Uses llama-server's /tokenize (Qwen3.5-4B vocabulary, the same as Underdog-Poodle-4B) only to
count; nothing is generated. Usage:
  python3 -I evals/os_terms/count_tokens.py [--url http://192.168.1.20:8080] [--agent PATH]
"""
import argparse
import json
import subprocess
import sys
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LOOKUPS = {
    "macos": ["open the dustbin", "open airdrop", "show stage manager and spaces and quick look", "hide the dok", "turn on night shift"],
    "windows": ["open the recycling been", "open snap layouts", "show clipboard history and virtual desktops", "open the run box", "turn on night light"],
}


def tokens(url, text):
    req = urllib.request.Request(url + "/tokenize", data=json.dumps({"content": text}).encode(),
                                 headers={"Content-Type": "application/json"})
    return len(json.load(urllib.request.urlopen(req, timeout=15))["tokens"])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--url", default="http://192.168.1.20:8080")
    ap.add_argument("--agent", default=str(ROOT / "agent/target/debug/nightfoll-agent"))
    a = ap.parse_args()
    out = {}
    for plat in ("macos", "windows"):
        block = subprocess.run([a.agent, "os-terms", "--platform", plat], capture_output=True, text=True, check=True).stdout.strip()
        row = {"core_tokens": tokens(a.url, block), "core_chars": len(block), "lookups": {}}
        for q in LOOKUPS[plat]:
            extra = subprocess.run([a.agent, "os-terms", "--platform", plat, "--lookup", q], capture_output=True, text=True, check=True).stdout.strip()
            row["lookups"][q] = tokens(a.url, extra) if extra else 0
        out[plat] = row
    print(json.dumps(out, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
