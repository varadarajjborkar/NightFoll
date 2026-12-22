u=$(osascript -e 'tell application "Safari" to get URL of current tab of front window' 2>&1) || { echo "FAIL no Safari window: $u"; exit 1; }
case "$u" in
  ""|missing*|*"/search?"*|*"?q="*|*"&q="*|*"ia=web"*|favorites*) echo "FAIL still on a search page or empty: $u"; exit 1 ;;
  http*) echo "PASS Safari left the search page: $u"; exit 0 ;;
esac
echo "FAIL Safari URL: $u"; exit 1
