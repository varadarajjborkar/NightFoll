f=$(ls "$HOME"/Documents/nf-test* 2>/dev/null | head -n 1)
[ -n "$f" ] || { echo "FAIL no ~/Documents/nf-test* file"; exit 1; }
grep -q "saved by the test bed" "$f" || { echo "FAIL $f lacks the line"; exit 1; }
n=0; pgrep -x TextEdit >/dev/null && n=$(osascript -e 'tell application "TextEdit" to count documents' 2>/dev/null || echo 0)  # an AppleEvent would launch it
[ "$n" = 0 ] || { echo "FAIL $f saved but TextEdit still has $n document(s) open"; exit 1; }
echo "PASS saved $f and TextEdit has no open document"
