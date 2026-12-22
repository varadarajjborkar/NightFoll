#!/bin/bash
# GUEST ONLY, VM up, SIP already off inside the VM (lume sip off, see runbook). Grants the test tools the
# privacy permissions so no consent dialog ever appears headless. Writes rows into the guest's TCC.db files:
#   system DB  Accessibility, ScreenCapture (screen recording), PostEvent, ListenEvent, AppleEvents -> System Events, TextEdit, Safari, Notes, Finder
#   user DB    the same AppleEvents row (the per-user store)
# Clients are executables by path (client_type 1, no code requirement). Nothing on the host is touched.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
CLIENTS=(/Users/lume/nf/bin/nightfoll-agent /Users/lume/nf/bin/nf-exec-mac /usr/bin/osascript /usr/sbin/screencapture
  /bin/bash /bin/zsh /usr/bin/sudo /usr/libexec/sshd-keygen-wrapper /usr/bin/python3)
TARGETS=(com.apple.systemevents com.apple.TextEdit com.apple.Safari com.apple.Notes com.apple.finder)
# the code requirement of each AppleEvents target, compiled by csreq in the guest (tccd checks it)
HEX=()   # parallel to TARGETS (macOS bash 3.2 has no associative arrays)
for t in "${TARGETS[@]}"; do
  HEX+=("$("$HERE/vmctl.sh" ssh nf-mac "csreq -r='identifier \"$t\" and anchor apple' -b /tmp/nf.csreq && xxd -p /tmp/nf.csreq | tr -d '\n'; rm -f /tmp/nf.csreq")")
done
SQL=""
for c in "${CLIENTS[@]}"; do
  for s in kTCCServiceAccessibility kTCCServiceScreenCapture kTCCServicePostEvent kTCCServiceListenEvent; do
    SQL+="INSERT OR REPLACE INTO access (service,client,client_type,auth_value,auth_reason,auth_version,indirect_object_identifier_type,indirect_object_identifier,flags) VALUES ('$s','$c',1,2,3,1,NULL,'UNUSED',0);"$'\n'
  done
  for i in "${!TARGETS[@]}"; do
    SQL+="INSERT OR REPLACE INTO access (service,client,client_type,auth_value,auth_reason,auth_version,indirect_object_identifier_type,indirect_object_identifier,indirect_object_code_identity,flags) VALUES ('kTCCServiceAppleEvents','$c',1,2,3,1,0,'${TARGETS[$i]}',X'${HEX[$i]}',0);"$'\n'
  done
done
printf '%s' "$SQL" | "$HERE/vmctl.sh" ssh nf-mac 'cat > /tmp/nf-tcc.sql
  sudo sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" < /tmp/nf-tcc.sql
  sqlite3 "$HOME/Library/Application Support/com.apple.TCC/TCC.db" < /tmp/nf-tcc.sql 2>/dev/null || true
  rm -f /tmp/nf-tcc.sql
  sudo killall tccd 2>/dev/null || true
  sudo sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" "select service, count(*) from access group by service"'
