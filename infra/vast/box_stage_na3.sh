#!/usr/bin/env bash
# Box side: unpack the image tars that arrived in /workspace/stage_na3 into /workspace/gdata_na, seed the images the v2 run already has, check, write READY.
# Safe to run repeatedly (tar skips nothing, but extraction of identical files is cheap); the uploader calls it after every tar and at the end.
set -u
S=/workspace/stage_na3
G=/workspace/gdata_na
mkdir -p $G
for t in $S/*.tar; do
  [ -f "$t" ] || continue
  [ -f "$t.done" ] && continue
  [ -f "$t.complete" ] || continue          # the uploader writes NAME.tar.complete after it verified the sha256 of the upload
  tar -xf "$t" -C $G && touch "$t.done" && echo "$(date -u +%FT%TZ) extracted $(basename $t)" >> /workspace/train/STAGE_NA3.log
done
# images of the earlier v2 box subset: the rows of this run name them under the same <job>/<relative path>
for j in gxgroundcua gxintentloc gxosatlaslinux gxosatlaswin gxshowui uground guiset guirilla guirilla_train; do
  for src in /workspace/gdata_v2/$j /workspace/train/data/$j; do
    [ -d "$src" ] && { mkdir -p $G/$j; { cp -aln "$src"/. $G/$j/ 2>/dev/null || cp -an "$src"/. $G/$j/ 2>/dev/null; }; }
  done
done
python3 /workspace/train/code_na3/infra/vast/box_ready_na3.py $G --write >> /workspace/train/STAGE_NA3.log 2>&1
tail -1 /workspace/train/STAGE_NA3.log
