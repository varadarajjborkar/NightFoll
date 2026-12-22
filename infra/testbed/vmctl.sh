#!/bin/bash
# Test bed VM control (macOS guests through Lume). Headless only: no window, no focus change, no sound.
#   vmctl.sh ram                    print free+inactive host RAM in GB, exit 1 when below 5.5 (NF_RAM_FLOOR)
#   vmctl.sh start <vm>             start headless (one VM at a time, RAM floor checked)
#   vmctl.sh stop <vm>              stop it
#   vmctl.sh restart <vm>           guest shutdown over ssh, wait until stopped, start again (lume restart is broken)
#   vmctl.sh ip <vm>                print the guest IP
#   vmctl.sh ssh <vm> <cmd...>      run a command in the guest (key login, user lume)
#   vmctl.sh status                 running VMs and host free RAM
set -euo pipefail
KEY="${NF_VM_KEY:-$HOME/nightfoll-data/vm/ssh/nf_vm_ed25519}"
FLOOR="${NF_RAM_FLOOR:-5.5}"
SSH_OPTS=(-i "$KEY" -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
  -o LogLevel=ERROR -o ConnectTimeout=8 -o BatchMode=yes)

ram_gb() {
  vm_stat | awk '/page size of/ {ps=$8} /Pages free/ {f=$3} /Pages inactive/ {i=$3} /Pages speculative/ {s=$3}
    END {gsub(/\./,"",f); gsub(/\./,"",i); gsub(/\./,"",s); printf "%.1f\n", (f+i+s)*ps/1073741824}'
}

running_vms() { lume ls 2>/dev/null | awk 'NR>1 && $0 ~ /running/ {print $1}'; }

vm_ip() { lume get "$1" --format json 2>/dev/null | python3 -I -c 'import json,sys; d=json.load(sys.stdin); d=d[0] if isinstance(d,list) else d; print(d.get("ipAddress") or "")'; }

cmd="${1:-status}"; shift || true
case "$cmd" in
  ram) g=$(ram_gb); echo "$g"; awk -v g="$g" -v f="$FLOOR" 'BEGIN{exit !(g>=f)}' ;;
  start)
    vm="$1"
    if [ -n "$(running_vms)" ]; then echo "another VM is running: $(running_vms)" >&2; exit 2; fi
    g=$(ram_gb)
    awk -v g="$g" -v f="$FLOOR" 'BEGIN{exit !(g>=f)}' || { echo "host free+inactive RAM $g GB < $FLOOR GB: not starting" >&2; exit 3; }
    lume run "$vm" --detach --display none --vnc disabled >/dev/null 2>&1
    for _ in $(seq 1 90); do
      ip=$(vm_ip "$vm" || true)
      if [ -n "$ip" ] && ssh "${SSH_OPTS[@]}" "lume@$ip" true 2>/dev/null; then echo "$vm up at $ip"; exit 0; fi
      sleep 4
    done
    echo "$vm did not come up in 6 minutes" >&2; exit 4 ;;
  stop) lume stop "$1" >/dev/null 2>&1 || true; echo "$1 stopped" ;;
  restart)
    vm="$1"; ip=$(vm_ip "$vm")
    [ -z "$ip" ] || ssh "${SSH_OPTS[@]}" "lume@$ip" 'sudo -n shutdown -h now' >/dev/null 2>&1 || true
    for _ in $(seq 1 45); do [ -z "$(running_vms)" ] && break; sleep 2; done
    [ -z "$(running_vms)" ] || lume stop "$vm" >/dev/null 2>&1 || true
    exec "$0" start "$vm" ;;
  ip) vm_ip "$1" ;;
  ssh) vm="$1"; shift; ip=$(vm_ip "$vm"); exec ssh "${SSH_OPTS[@]}" "lume@$ip" "$@" ;;
  status) echo "host free+inactive RAM: $(ram_gb) GB"; lume ls 2>/dev/null ;;
  *) sed -n 2,11p "$0"; exit 2 ;;
esac
