#!/usr/bin/env python3
"""Repository text-style gate.

Rules for every tracked text file:
  1. no em dash (U+2014)
  2. no trailing whitespace on any line
  3. no blank lines at the end of the file
  4. exactly one final newline (empty files are allowed)

Usage:
  python3 scripts/check_style.py          check all git-tracked files
  python3 scripts/check_style.py --fix    rewrite offending files in place
  python3 scripts/check_style.py FILE...  check only the given files
"""

import subprocess
import sys
from pathlib import Path

EM_DASH = "\u2014"
BINARY_SUFFIXES = {
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".icns", ".pdf",
    ".zip", ".gz", ".tar", ".parquet", ".bin", ".gguf", ".safetensors",
    ".pt", ".onnx", ".mlmodel", ".wav", ".mp3", ".m4a", ".mov", ".mp4",
}


def tracked_files() -> list[Path]:
    out = subprocess.run(
        ["git", "ls-files", "-z"], capture_output=True, check=True
    ).stdout.decode()
    return [Path(p) for p in out.split("\0") if p]


def is_text(path: Path, data: bytes) -> bool:
    if path.suffix.lower() in BINARY_SUFFIXES:
        return False
    return b"\0" not in data[:8192]


def problems_in(text: str) -> list[str]:
    found = []
    for n, line in enumerate(text.split("\n"), start=1):
        if EM_DASH in line:
            found.append(f"line {n}: em dash")
        if line != line.rstrip():
            found.append(f"line {n}: trailing whitespace")
    if text:
        if not text.endswith("\n"):
            found.append("missing final newline")
        elif text.endswith("\n\n"):
            found.append("blank lines at end of file")
    return found


def fixed(text: str) -> str:
    lines = [line.rstrip().replace(EM_DASH, ", ") for line in text.split("\n")]
    body = "\n".join(lines).rstrip("\n")
    return body + "\n" if body else ""


def main(argv: list[str]) -> int:
    fix = "--fix" in argv
    targets = [Path(a) for a in argv if not a.startswith("--")] or tracked_files()
    bad = 0
    for path in targets:
        if not path.is_file():
            continue
        data = path.read_bytes()
        if not is_text(path, data):
            continue
        text = data.decode("utf-8", errors="replace")
        issues = problems_in(text)
        if not issues:
            continue
        if fix:
            path.write_text(fixed(text), encoding="utf-8")
            print(f"fixed {path}")
            continue
        bad += 1
        for issue in issues[:10]:
            print(f"{path}: {issue}")
        if len(issues) > 10:
            print(f"{path}: ... {len(issues) - 10} more")
    if bad:
        print(f"\nstyle check failed in {bad} file(s); run with --fix")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
