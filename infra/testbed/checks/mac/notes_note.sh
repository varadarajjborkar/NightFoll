# Notes keeps a plain snippet of every note in its SQLite store; read it instead of scripting Notes (which hangs headless).
db="$HOME/Library/Group Containers/group.com.apple.notes/NoteStore.sqlite"
[ -f "$db" ] || { echo "FAIL no Notes store yet"; exit 1; }
rows=$(sqlite3 -readonly "$db" "select coalesce(ZTITLE1,'') || ' | ' || coalesce(ZSNIPPET,'') from ZICCLOUDSYNCINGOBJECT where lower(coalesce(ZTITLE1,'') || coalesce(ZSNIPPET,'')) like '%buy milk%'" 2>&1)
[ -n "$rows" ] || { echo "FAIL no note with buy milk"; exit 1; }
echo "PASS a note contains buy milk: $(echo "$rows" | head -n 1)"; exit 0
