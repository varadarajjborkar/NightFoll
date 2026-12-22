#!/bin/bash
# Build the small unattend disc (Autounattend.xml, nf-setup.ps1, nf_key.pub) on the Mac and print its path.
# The guest password comes from the Keychain item nightfoll-vm-win (account nf) and is only written into
# the disc, never printed. The disc is deleted from the Mac after it is copied to the laptop.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out="${1:-$HOME/nightfoll-data/vm/win/unattend.iso}"
pub="${NF_WIN_KEY:-$HOME/nightfoll-data/vm/ssh/nf_win_ed25519}.pub"
mkdir -p "$(dirname "$out")"
stage=$(mktemp -d "${TMPDIR:-/tmp}/nf-unattend.XXXXXX")
trap 'rm -rf "$stage"' EXIT
pw=$(security find-generic-password -s nightfoll-vm-win -a nf -w)
python3 -I - "$here/autounattend.xml.tmpl" "$stage/Autounattend.xml" "$pw" <<'PY'
import sys
src, dst, pw = sys.argv[1:4]
t = open(src, encoding="utf8").read().replace("@NF_USER@", "nf").replace("@NF_PASSWORD@", pw)
open(dst, "w", encoding="utf8").write(t)
PY
unset pw
cp "$here/nf-setup.ps1" "$stage/nf-setup.ps1"
cp "$pub" "$stage/nf_key.pub"
rm -f "$out"
hdiutil makehybrid -quiet -iso -joliet -default-volume-name NFUNATTEND -o "$out" "$stage"
echo "$out"
