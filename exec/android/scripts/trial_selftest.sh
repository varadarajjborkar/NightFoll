#!/bin/sh
# Self-test of trial.sh's option handling, with no phone, no adb, no build and no model: the run
# that copies its output to a log must keep the options it was given (it once ran every --act
# as a dry run). Run: exec/android/scripts/trial_selftest.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export NF_TRIAL_SKIP_BUILD=1 NF_TRIAL_LOG_DIR="$tmp"
fail=0
check() {
  # $1 label, $2 pattern that must be in the output, $3 pattern that must not be
  if ! printf '%s' "$out" | grep -q -- "$2"; then echo "FAIL $1: missing '$2'"; fail=1; fi
  if [ -n "${3:-}" ] && printf '%s' "$out" | grep -q -- "$3"; then echo "FAIL $1: found '$3'"; fail=1; fi
}
out=$(sh "$here/trial.sh" --mock --act --steps 0 </dev/null 2>&1)
check "logged --act" "== ACT" "DRY RUN"
out=$(sh "$here/trial.sh" --mock --steps 0 </dev/null 2>&1)
check "logged dry run" "DRY RUN" "== ACT"
out=$(sh "$here/trial.sh" --mock --act --steps 0 --no-log </dev/null 2>&1)
check "unlogged --act" "== ACT" "DRY RUN"
check "no log line" "== done" "== log:"
n=$(ls "$tmp" | wc -l | tr -d ' ')
[ "$n" = 2 ] || { echo "FAIL: expected 2 log files, found $n"; fail=1; }
cat "$tmp"/*.log | grep -q "== ACT" || { echo "FAIL: the log does not hold the act banner"; fail=1; }
if [ "$fail" = 0 ]; then echo "trial_selftest: ok"; else exit 1; fi
