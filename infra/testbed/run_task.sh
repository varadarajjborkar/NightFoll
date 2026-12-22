#!/bin/bash
# Send text requests to the NightFoll agent running inside a test VM, with evidence, and judge the result.
#
#   run_task.sh <vm> --task <id>              a task from tasks/<os>.tsv (utterances + pre + check)
#   run_task.sh <vm> "<utterance>" ["<next>"...]   ad hoc: one repl session, no check (result "ran")
#   run_task.sh <vm> --task <id> --keep       do not stop the VM afterwards (default: leave it as found)
#
# Output: ~/nightfoll-data/testbed/runs/<vm>/<timestamp>-<id>/ with agent.log, requests.txt, before.png,
# after.png, state.json (apps, windows, front AX tree), check.txt, result.json. Prints PASS, FAIL or RAN.
# Exit 0 on PASS or RAN, 1 on FAIL, 2 on a driver error. The VM must be up (vmctl.sh start <vm>).
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
KEY="${NF_VM_KEY:-$HOME/nightfoll-data/vm/ssh/nf_vm_ed25519}"
SSH=(ssh -i "$KEY" -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
  -o LogLevel=ERROR -o BatchMode=yes -o ConnectTimeout=8)
SCP=(scp -i "$KEY" -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
  -o LogLevel=ERROR -o BatchMode=yes)
TIMEOUT="${NF_TASK_TIMEOUT:-240}"
# macOS has no timeout(1): perl's alarm survives exec, so the command is killed after N seconds
nf_timeout() { local s="$1"; shift; perl -e 'alarm shift; exec @ARGV or die "exec failed: $!"' "$s" "$@"; }

vm="${1:?usage: run_task.sh <vm> --task <id> | \"<utterance>\"...}"; shift
case "$vm" in nf-mac*) os=mac ;; nf-win*) os=win ;; *) echo "unknown vm $vm" >&2; exit 2 ;; esac
ip="$("$HERE/vmctl.sh" ip "$vm")"
[ -n "$ip" ] || { echo "$vm is not running (vmctl.sh start $vm)" >&2; exit 2; }
user=lume; [ "$os" = win ] && user=nf
NFDIR=/Users/lume/nf; [ "$os" = win ] && NFDIR='C:/nf'
g() { "${SSH[@]}" "$user@$ip" "$@"; }

id=adhoc; lines=(); check=""; pre="common"
if [ "${1:-}" = "--task" ]; then
  id="$2"; shift 2
  row="$(awk -F'\t' -v id="$id" '$1==id' "$HERE/tasks/$os.tsv")"
  [ -n "$row" ] || { echo "no task $id in tasks/$os.tsv" >&2; exit 2; }
  IFS=$'\t' read -r _ pre check utt <<<"$row"
  IFS='|' read -r -a lines <<<"$utt"
else
  lines=("$@")
fi
[ "${#lines[@]}" -gt 0 ] || { echo "no utterance" >&2; exit 2; }

ts="$(date +%Y%m%d-%H%M%S)"
out="$HOME/nightfoll-data/testbed/runs/$vm/$ts-$id"; mkdir -p "$out"
printf '%s\n' "${lines[@]}" > "$out/requests.txt"
rdir="$NFDIR/runs/$ts-$id"

# 1. known starting state, then a before screenshot
if [ "$pre" != "-" ] && [ -f "$HERE/pre/$os/$pre.sh" ]; then g "$NFDIR/gui bash -s" < "$HERE/pre/$os/$pre.sh" >"$out/pre.txt" 2>&1; fi
g "mkdir -p $rdir && $NFDIR/gui /usr/sbin/screencapture -x $rdir/before.png" 2>/dev/null
# 2. the agent, one repl session, in the guest GUI session; requests on stdin, ":q" last
t0=$(date +%s)
{ printf '%s\n' "${lines[@]}"; echo ":q"; } | nf_timeout "$TIMEOUT" "${SSH[@]}" "$user@$ip" \
  "$NFDIR/gui $NFDIR/bin/nightfoll-agent --config $NFDIR/config.toml repl" > "$out/agent.log" 2>&1
agent_rc=$?
secs=$(( $(date +%s) - t0 ))
sleep 2
# 3. evidence: after screenshot and the final AX state (read only)
g "$NFDIR/gui /usr/sbin/screencapture -x $rdir/after.png" 2>/dev/null
"${SCP[@]}" -q "$user@$ip:$rdir/before.png" "$out/before.png" 2>/dev/null
"${SCP[@]}" -q "$user@$ip:$rdir/after.png" "$out/after.png" 2>/dev/null
[ "$os" = mac ] && nf_timeout 60 "$HERE/lib/nfx.py" "$vm" state "$out/state.json" 2>/dev/null
# 4. the check
verdict=RAN; detail="no check for ad hoc requests"
if [ -n "$check" ] && [ "$check" != "-" ]; then
  if [ -f "$HERE/checks/$os/$check.sh" ]; then
    g "$NFDIR/gui bash -s" < "$HERE/checks/$os/$check.sh" > "$out/check.txt" 2>&1 && verdict=PASS || verdict=FAIL
    detail="$(tail -n 1 "$out/check.txt")"
  else verdict=FAIL; detail="missing check script checks/$os/$check.sh"; fi
fi
python3 -I - "$out/result.json" "$vm" "$id" "$verdict" "$detail" "$secs" "$agent_rc" <<'PY'
import json, sys
p, vm, tid, v, d, secs, rc = sys.argv[1:8]
json.dump({"vm": vm, "task": tid, "verdict": v, "detail": d, "seconds": int(secs), "agent_rc": int(rc)}, open(p, "w"), indent=1)
PY
echo "$verdict $vm $id (${secs}s, agent rc $agent_rc) $detail"
echo "evidence: $out"
[ "$verdict" = FAIL ] && exit 1
exit 0
