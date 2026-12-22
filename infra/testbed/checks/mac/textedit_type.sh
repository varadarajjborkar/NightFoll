t=$(osascript -e 'tell application "TextEdit" to get text of document 1' 2>&1) || { echo "FAIL no TextEdit document: $t"; exit 1; }
case "$t" in *"hello from the test bed"*) echo "PASS TextEdit document 1 holds the line"; exit 0 ;; esac
echo "FAIL TextEdit text is: $t"; exit 1
