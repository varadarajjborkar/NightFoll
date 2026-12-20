#!/bin/sh
# Smoke test for nf-exec-android against a phone (or the built-in fake phone).
#
#   exec/android/scripts/smoke.sh --mock            no phone needed
#   exec/android/scripts/smoke.sh                   the one adb device, read-only calls only
#   exec/android/scripts/smoke.sh --device SERIAL   pick a device (host:port for wireless)
#   exec/android/scripts/smoke.sh --act             also swipe up and down once (touches the phone)
#
# Read-only mode runs device_info, app_list_running, ui_tree and screen_capture. Nothing is
# changed on the phone unless --act is given.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
bin="$here/target/release/nf-exec-android"
[ -x "$bin" ] || (cd "$here" && cargo build --release --quiet)
dev=""
act=0
while [ $# -gt 0 ]; do
  case "$1" in
    --mock) dev="--mock" ;;
    --device) shift; dev="--device $1" ;;
    --act) act=1 ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
  shift
done
run() {
  # shellcheck disable=SC2086
  "$bin" $dev --call "$1" "${2:-{\}}"
}
echo "== device_info"; run device_info | head -30
echo "== app_list_running"; run app_list_running | head -20
echo "== ui_tree (first 25 lines)"; run ui_tree | sed -n 1,40p
echo "== screen_capture"; run screen_capture | grep -E '"(ok|width|height|screen_per_pixel|blank)"'
if [ "$act" = 1 ]; then
  echo "== ui_swipe up, then down (one video forward and back)"
  run ui_swipe '{"direction":"up"}' | grep -E '"(ok|summary)"'
  sleep 1
  run ui_swipe '{"direction":"down"}' | grep -E '"(ok|summary)"'
fi
