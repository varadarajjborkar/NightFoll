#!/bin/bash
# Copy the release agent and executor into the nf-mac guest (~/nf/bin) with the guest config.
#   install_agent.sh [agent-binary] [executor-binary]     defaults: the main checkout's release builds
# The VM must be up. Binaries are built for minos 11 and 14, fine for the macOS 26 guest.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="${NF_MAIN_CHECKOUT:-$HOME/Desktop/nightfall/nightfoll}"
AGENT="${1:-$ROOT/agent/target/release/nightfoll-agent}"
EXEC="${2:-$ROOT/exec/mac/.build/release/nf-exec-mac}"
KEY="${NF_VM_KEY:-$HOME/nightfoll-data/vm/ssh/nf_vm_ed25519}"
O=(-i "$KEY" -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o BatchMode=yes)
ip="$("$HERE/vmctl.sh" ip nf-mac)"; [ -n "$ip" ] || { echo "nf-mac is not running" >&2; exit 2; }
stage="$(mktemp -d)"; trap 'rm -rf "$stage"' EXIT
cp "$AGENT" "$stage/nightfoll-agent"; cp "$EXEC" "$stage/nf-exec-mac"   # one consistent copy, builds may be running
ssh "${O[@]}" "lume@$ip" 'mkdir -p ~/nf/bin ~/nf/runs'
scp "${O[@]}" -q "$stage/nightfoll-agent" "$stage/nf-exec-mac" "lume@$ip:nf/bin/"
scp "${O[@]}" -q "$HERE/guest/config.mac.toml" "lume@$ip:nf/config.toml"
ssh "${O[@]}" "lume@$ip" 'chmod +x ~/nf/bin/*; xattr -c ~/nf/bin/* 2>/dev/null; codesign --force --sign - ~/nf/bin/* 2>&1 | tail -2; ls -la ~/nf/bin; shasum -a 256 ~/nf/bin/*'
shasum -a 256 "$stage"/* | sed 's#'"$stage"'#host#'
