#!/bin/bash
# Copy the Windows agent and executor builds, the config and the test-bed helper scripts into the guest (C:\nf).
#   install_win.sh [agent.exe] [exec.exe]     defaults: the testbed-win release builds
# Build them on the Mac (never on the laptop): see docs/runbooks/testbed-vms.md, "Windows guest on the laptop".
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); tb=$(cd "$here/.." && pwd)
T="${CARGO_TARGET_DIR_WIN:-$HOME/nightfoll-data/cargo-target-testbed-win}/x86_64-pc-windows-gnu/release"
agent="${1:-$T/nightfoll-agent.exe}"; exec_="${2:-$T/nf-exec-win.exe}"
v="$here/vmctl-win.sh"
"$v" ssh 'New-Item -ItemType Directory -Force C:\nf\bin, C:\nf\checks, C:\nf\pre, C:\nf\runs | Out-Null; Get-Process nightfoll-agent, nf-exec-win -ea 0 | Stop-Process -Force; exit 0'
"$v" scp "$agent" C:/nf/bin/nightfoll-agent.exe
"$v" scp "$exec_" C:/nf/bin/nf-exec-win.exe
"$v" scp "$tb/guest/config.win.toml" C:/nf/config.toml
"$v" scp "$here/nf-igui.ps1" C:/nf/nf-igui.ps1
"$v" scp "$here/shot.ps1" C:/nf/shot.ps1
for f in "$tb"/checks/win/*.ps1; do "$v" scp "$f" "C:/nf/checks/$(basename "$f")"; done
for f in "$tb"/pre/win/*.ps1; do "$v" scp "$f" "C:/nf/pre/$(basename "$f")"; done
echo "installed: $(basename "$agent") $(basename "$exec_") config, helpers, checks, pre scripts"
