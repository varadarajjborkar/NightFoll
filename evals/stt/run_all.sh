#!/bin/sh
# Run every python-driven engine over both sets sequentially (one process at a time).
cd "$(dirname "$0")"
for e in "$@"; do
  for s in commands indian; do
    python bench.py --engine "$e" --set "$s" || echo "FAILED $e $s"
  done
done
