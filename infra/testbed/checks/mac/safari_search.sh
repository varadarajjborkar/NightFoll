u=$(osascript -e 'tell application "Safari" to get URL of current tab of front window' 2>&1) || { echo "FAIL no Safari window: $u"; exit 1; }
case "$u" in *penguin*) echo "PASS Safari is on a search for penguin: $u"; exit 0 ;; esac
echo "FAIL Safari URL: $u"; exit 1
