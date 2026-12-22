#!/bin/bash
# Mac side control of the Windows test guest that runs on the laptop (QEMU with WHPX, folder C:\nightfoll-vm).
#   vmctl-win.sh status            guest state and laptop available RAM
#   vmctl-win.sh start [install]   start the guest (install: attach the Windows ISO and the unattend disc)
#   vmctl-win.sh stop | kill       ACPI power off (hard after 60 s) | quit QEMU now
#   vmctl-win.sh push              copy nfvm.ps1 to the laptop
#   vmctl-win.sh mon '<cmd>'       QEMU monitor command, for example 'sendkey ret'
#   vmctl-win.sh shot <name>       console screenshot to ~/nightfoll-data/testbed/shots-win/<name>.png (does not touch the Mac screen)
#   vmctl-win.sh ssh <cmd...>      run a PowerShell command in the guest (key login, user nf, through the laptop)
#   vmctl-win.sh scp <src> <dst>   copy a file into the guest (dst like C:/nf/bin/)
#   vmctl-win.sh wait [seconds]    wait for guest ssh
# The guest listens on 127.0.0.1:22222 (ssh) and :5901 (VNC) of the laptop only; the Mac reaches it with ProxyJump.
set -euo pipefail
HOST="${NF_WIN_HOST:-nightfoll-gpu}"
KEY="${NF_WIN_KEY:-$HOME/nightfoll-data/vm/ssh/nf_win_ed25519}"
here=$(cd "$(dirname "$0")" && pwd)
GSSH=(-i "$KEY" -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR
  -o ConnectTimeout=30 -o BatchMode=yes -o "ProxyJump=$HOST" -p 22222)

lps() { # run nfvm.ps1 on the laptop (elevated ssh session, default shell is cmd)
  ssh -o BatchMode=yes -o ConnectTimeout=10 "$HOST" powershell -NoProfile -ExecutionPolicy Bypass -File C:/nightfoll-vm/nfvm.ps1 "$@"
}
enc() { printf '%s' "$1" | iconv -t UTF-16LE | base64 | tr -d '\n'; }

cmd="${1:-status}"; shift || true
case "$cmd" in
  push) scp -q "$here/nfvm.ps1" "$HOST:C:/nightfoll-vm/nfvm.ps1" ;;
  status) lps status ;;
  start) if [ "${1:-}" = install ]; then lps start -Install; else lps start; fi ;;
  stop) lps stop ;;
  kill) lps kill ;;
  mon) lps mon "\"$1\"" ;;
  shot)
    name="${1:-shot}"; mkdir -p "$HOME/nightfoll-data/testbed/shots-win"
    lps shot "$name" >/dev/null
    scp -q "$HOST:C:/nightfoll-vm/shots/$name.png" "$HOME/nightfoll-data/testbed/shots-win/$name.png"
    echo "$HOME/nightfoll-data/testbed/shots-win/$name.png" ;;
  ssh) ssh "${GSSH[@]}" nf@127.0.0.1 "powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand $(enc "\$ProgressPreference='SilentlyContinue'; $*")" ;;
  scp) scp -q "${GSSH[@]/-p/-P}" "$1" "nf@127.0.0.1:$2" ;;
  wait)
    # The guest shell is PowerShell, so the probe is "exit 0" (there is no "true" there).
    n="${1:-600}"; end=$((SECONDS + n))
    while [ "$SECONDS" -lt "$end" ]; do
      ssh "${GSSH[@]/ConnectTimeout=30/ConnectTimeout=20}" nf@127.0.0.1 'exit 0' >/dev/null 2>&1 && { echo "guest ssh up"; exit 0; }
      sleep 5
    done
    echo "guest ssh not up after $n s" >&2; exit 4 ;;
  *) sed -n 2,14p "$0"; exit 2 ;;
esac
