#!/bin/bash
# One-time setup of the macOS test VM nf-mac. Run on the host with the VM up and the image's default
# login (lume / lume, a public default of the Lume image). Changes the GUEST only. Stages:
#   1  host SSH key, passwordless sudo for the test user, new random password (Keychain nightfoll-vm-mac)
#   rotate  new password [a-z0-9-]{24} (the only form `lume sip` accepts), then re-run stage 2
#   3  literal typing: no auto-capitalisation, spelling correction, text completion or smart quotes
#   2  auto-login (kcpassword) so a GUI session exists headless; no sleep, no screen saver, no lock
# Later stages: setup_mac_guest_tcc.sh (SIP off, TCC grants), install_agent.sh (binaries and config).
set -euo pipefail
KEYDIR="$HOME/nightfoll-data/vm/ssh"
SSHK=(ssh -i "$KEYDIR/nf_vm_ed25519" -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o BatchMode=yes)
ip="$(lume get nf-mac --format json | python3 -I -c 'import json,sys; d=json.load(sys.stdin); d=d[0] if isinstance(d,list) else d; print(d["ipAddress"])')"
stage="${1:?stage 1 or 2}"
case "$stage" in
1)
  PUB="$(cat "$KEYDIR/nf_vm_ed25519.pub")"
  lume ssh nf-mac -t 30 "mkdir -p ~/.ssh && chmod 700 ~/.ssh && echo '$PUB' >> ~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys && echo lume | sudo -S -p '' sh -c 'echo \"lume ALL=(ALL) NOPASSWD: ALL\" > /etc/sudoers.d/nf-testbed && chmod 440 /etc/sudoers.d/nf-testbed'" >/dev/null
  "${SSHK[@]}" "lume@$ip" 'sudo -n true'
  if ! security find-generic-password -s nightfoll-vm-mac -a lume >/dev/null 2>&1; then
    security add-generic-password -s nightfoll-vm-mac -a lume -w "$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 28)"
  fi
  # the new password travels on stdin only; it is never printed or put on a command line of the host
  security find-generic-password -s nightfoll-vm-mac -a lume -w | "${SSHK[@]}" "lume@$ip" \
    'read -r new; sudo -n sysadminctl -resetPasswordFor lume -newPassword "$new" -adminUser lume -adminPassword lume >/dev/null 2>&1; echo rc=$?'
  ;;
rotate)
  # current password (Keychain) and the new one go to the guest on stdin only; Keychain is updated after the guest accepts it
  new="$(LC_ALL=C tr -dc 'a-z0-9' </dev/urandom | head -c 24 || true)"   # head closes the pipe: SIGPIPE is expected
  cur="$(security find-generic-password -s nightfoll-vm-mac -a lume -w)"
  rc="$(printf '%s\n%s\n' "$cur" "$new" | "${SSHK[@]}" "lume@$ip" \
    'read -r cur; read -r new; sudo -n sysadminctl -resetPasswordFor lume -newPassword "$new" -adminUser lume -adminPassword "$cur" >/dev/null 2>&1; echo $?')"
  [ "$rc" = 0 ] || { echo "guest refused the password change (rc=$rc); Keychain unchanged" >&2; exit 1; }
  security add-generic-password -U -s nightfoll-vm-mac -a lume -w "$new"
  echo "password rotated (length ${#new}, charset a-z0-9)"
  ;;
2)
  # kcpassword: the password XORed with the fixed macOS key, padded to a multiple of 12 bytes
  security find-generic-password -s nightfoll-vm-mac -a lume -w | python3 -I -c '
import sys
key = [0x7D,0x89,0x52,0x23,0xD2,0xBC,0xDD,0xEA,0xA3,0xB9,0x1F]
b = list(sys.stdin.read().strip().encode())
b += [0] * (-len(b) % 12 or (12 if len(b) % 12 == 0 else 0))
sys.stdout.write(bytes(c ^ key[i % len(key)] for i, c in enumerate(b)).hex())' | "${SSHK[@]}" "lume@$ip" \
    'read -r hex; echo "$hex" | xxd -r -p | sudo -n tee /etc/kcpassword >/dev/null; sudo -n chmod 600 /etc/kcpassword
     sudo -n defaults write /Library/Preferences/com.apple.loginwindow autoLoginUser lume
     sudo -n pmset -a sleep 0 displaysleep 0 disksleep 0 >/dev/null
     sudo -n defaults write /Library/Preferences/com.apple.screensaver loginWindowIdleTime 0 2>/dev/null || true
     defaults -currentHost write com.apple.screensaver idleTime 0
     defaults write com.apple.screensaver askForPassword -int 0
     defaults write com.apple.TextEdit RichText -int 0
     defaults write com.apple.TextEdit NSShowAppCentricOpenPanelInsteadOfUntitledFile -bool false
     echo done'
  ;;
3)
  "${SSHK[@]}" "lume@$ip" 'for k in NSAutomaticCapitalizationEnabled NSAutomaticSpellingCorrectionEnabled NSAutomaticTextCompletionEnabled \
      NSAutomaticQuoteSubstitutionEnabled NSAutomaticDashSubstitutionEnabled NSAutomaticPeriodSubstitutionEnabled; do
      defaults write -g "$k" -bool false; done
    defaults write com.apple.TextEdit NSAutomaticSpellingCorrectionEnabled -bool false
    defaults write com.apple.TextEdit NSAutomaticTextCompletionEnabled -bool false
    defaults write com.apple.TextEdit CheckSpellingWhileTyping -bool false
    echo done'
  ;;
esac
