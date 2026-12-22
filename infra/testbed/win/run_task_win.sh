#!/bin/bash
# Send text requests to the NightFoll agent inside the Windows guest, with evidence, and judge the result.
#   run_task_win.sh --task <id>                 a task from tasks/win.tsv (utterances, pre, check)
#   run_task_win.sh "<utterance>" ["<next>"...] ad hoc, one repl session, result RAN
# Evidence: ~/nightfoll-data/testbed/runs/nf-win/<timestamp>-<id>/ (agent.log, requests.txt, before.png,
# after.png, check.txt, result.json). Prints PASS, FAIL or RAN. Exit 0 on PASS or RAN, 1 on FAIL, 2 on a driver error.
# The guest must be up (vmctl-win.sh start, wait) and the caller holds the laptop lock when the planner is used:
#   ~/nightfoll-data/coordinator/laptop_lock.sh acquire testbed-win ... release testbed-win
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); tb=$(cd "$here/.." && pwd)
v="$here/vmctl-win.sh"
TIMEOUT="${NF_TASK_TIMEOUT:-300}"
id=adhoc; lines=(); check=""; pre=common
if [ "${1:-}" = "--task" ]; then
  id="$2"; shift 2
  row=$(awk -F'\t' -v id="$id" '$1==id' "$tb/tasks/win.tsv")
  [ -n "$row" ] || { echo "no task $id in tasks/win.tsv" >&2; exit 2; }
  IFS=$'\t' read -r _ pre check utt <<<"$row"
  IFS='|' read -r -a lines <<<"$utt"
else
  lines=("$@")
fi
[ "${#lines[@]}" -gt 0 ] || { echo "no utterance" >&2; exit 2; }
ts=$(date +%Y%m%d-%H%M%S)
out="$HOME/nightfoll-data/testbed/runs/nf-win/$ts-$id"; mkdir -p "$out"
printf '%s\n' "${lines[@]}" > "$out/requests.txt"
rd="C:/nf/runs/$ts-$id"; rdw="C:\\nf\\runs\\$ts-$id"
igui() { # igui <script> <out> <timeout> [script args]
  "$v" ssh "& C:\\nf\\nf-igui.ps1 -Script '$1' -Out '$2' -TimeoutSec $3 -ScriptArgs '${4:-}'"
}

"$v" ssh "New-Item -ItemType Directory -Force '$rdw' | Out-Null" >/dev/null || { echo "guest not reachable" >&2; exit 2; }
{ printf '%s\n' "${lines[@]}"; echo ":q"; } > "$out/stdin.txt"
"$v" scp "$out/stdin.txt" "$rd/stdin.txt"
cat > "$out/job.ps1" <<PS
\$env:NIGHTFOLL_CONFIG = 'C:\\nf\\config.toml'
Get-Content '$rdw\\stdin.txt' | & 'C:\\nf\\bin\\nightfoll-agent.exe' --config 'C:\\nf\\config.toml' repl
Write-Output "agent exit \$LASTEXITCODE"
PS
"$v" scp "$out/job.ps1" "$rd/job.ps1"
[ "$pre" = "-" ] || igui "C:\\nf\\pre\\$pre.ps1" "$rdw\\pre.out" 90 > "$out/pre.txt" 2>&1
igui 'C:\nf\shot.ps1' "$rdw\\s1.out" 60 "$rdw\\before.png" > /dev/null 2>&1
t0=$(date +%s)
igui "$rdw\\job.ps1" "$rdw\\agent.out" "$TIMEOUT" > "$out/agent.log" 2>&1
agent_rc=$?
secs=$(( $(date +%s) - t0 ))
sleep 2
igui 'C:\nf\shot.ps1' "$rdw\\s2.out" 60 "$rdw\\after.png" > /dev/null 2>&1
for f in before after; do
  "$v" ssh "[Convert]::ToBase64String([IO.File]::ReadAllBytes('$rdw\\$f.png'))" 2>/dev/null | tr -d '\r\n' | base64 -d > "$out/$f.png" 2>/dev/null || true
done
verdict=RAN; detail="no check for ad hoc requests"
if [ -n "$check" ] && [ "$check" != "-" ]; then
  igui "C:\\nf\\checks\\$check.ps1" "$rdw\\check.out" 90 > "$out/check.txt" 2>&1; check_rc=$?
  # A check must say PASS itself and exit 0: silence is a failure.
  detail=$(tr -d '\r' < "$out/check.txt" | grep -E '^(PASS|FAIL)' | tail -n 1)
  verdict=FAIL
  case "$detail" in
    PASS*) [ "$check_rc" = 0 ] && verdict=PASS ;;
    "") detail="the check printed neither PASS nor FAIL (rc $check_rc)" ;;
  esac
fi
python3 -I - "$out/result.json" nf-win "$id" "$verdict" "$detail" "$secs" "$agent_rc" <<'PY'
import json, sys
p, vm, tid, v, d, secs, rc = sys.argv[1:8]
json.dump({"vm": vm, "task": tid, "verdict": v, "detail": d, "seconds": int(secs), "agent_rc": int(rc)}, open(p, "w"), indent=1)
PY
echo "$verdict nf-win $id (${secs}s, agent rc $agent_rc) $detail"
echo "evidence: $out"
[ "$verdict" = FAIL ] && exit 1
exit 0
