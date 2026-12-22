# Known starting state for a task: the test apps stopped, test files removed. Runs in the guest GUI session.
# No AppleScript here: sending an AppleEvent to an app that is not running launches it, and Notes scripting hangs headless.
for a in TextEdit Safari Notes "System Settings"; do pkill -x "$a" 2>/dev/null || true; done
sleep 1
for a in TextEdit Safari Notes "System Settings"; do pkill -9 -x "$a" 2>/dev/null || true; done
rm -rf "$HOME/Library/Saved Application State/com.apple.TextEdit.savedState" "$HOME/Library/Containers/com.apple.TextEdit/Data/Library/Saved Application State/com.apple.TextEdit.savedState" 2>/dev/null
rm -f "$HOME"/Documents/nf-test*
exit 0
