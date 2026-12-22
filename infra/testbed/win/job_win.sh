#!/bin/bash
# One queued job (laptop_jobs.py) for a batch of smoke tasks with one guest boot: boot, run each task, power off.
#   job_win.sh <task id>...
# The guest is powered off however the job ends, so it never runs next to other jobs. Laptop available RAM is
# logged every 30 s to ~/nightfoll-data/testbed/runs/nf-win/mem.log.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); v="$here/vmctl-win.sh"
BOOT_WAIT="${NF_WIN_BOOT_WAIT:-420}"
log="$HOME/nightfoll-data/testbed/runs/nf-win/mem.log"; mkdir -p "$(dirname "$log")"
( while :; do echo "$(date '+%F %T') $("$v" status 2>/dev/null | tr -d '\r' | tr '\n' ' ')" >> "$log"; sleep 30; done ) &
mem=$!

power_off() {
  kill "$mem" 2>/dev/null
  "$v" status | grep -q 'guest: stopped' && return
  "$v" ssh 'shutdown /s /t 0' >/dev/null 2>&1
  for _ in $(seq 1 18); do "$v" status | grep -q 'guest: stopped' && break; sleep 10; done
  "$v" status | grep -q 'guest: stopped' || "$v" stop # ACPI, then hard after 60 s
  "$v" status
}
trap power_off EXIT
# The runner sends TERM and then KILL 10 s later: hand the power off to a process of its own session.
on_term() {
  trap - EXIT
  kill "$mem" 2>/dev/null
  python3 -I -c 'import subprocess,sys; subprocess.Popen([sys.argv[1], "stop"], start_new_session=True)' "$v"
  exit 143
}
trap on_term TERM INT

# The start refuses under 3.8 GB available: give the laptop five minutes to get there.
up=0
for _ in $(seq 1 10); do "$v" start && { up=1; break; }; sleep 30; done
[ "$up" = 1 ] || { echo "GIVING UP: the guest did not start" >&2; exit 2; }
echo "waiting up to $BOOT_WAIT s for guest ssh"
"$v" wait "$BOOT_WAIT" || { echo "GIVING UP: no guest ssh after $BOOT_WAIT s, powering the guest off" >&2; exit 2; }
sleep 60 # let the auto-logon desktop settle
"$here/install_win.sh" || { echo "GIVING UP: could not deploy into the guest" >&2; exit 2; }
# The interactive-session driver must work before any task counts.
"$v" ssh '& C:\nf\nf-igui.ps1 -Script C:\nf\shot.ps1 -Out C:\nf\selftest.out -TimeoutSec 90 -ScriptArgs C:\nf\selftest.png' \
  || { echo "GIVING UP: the desktop session driver failed" >&2; exit 2; }
rc=0
for t in "$@"; do "$here/run_task_win.sh" --task "$t" || rc=1; done
exit $rc
