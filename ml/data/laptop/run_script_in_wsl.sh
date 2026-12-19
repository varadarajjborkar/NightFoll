#!/bin/bash
f=$1; shift
b=$(basename $f)
scp -q "$f" nightfoll-gpu:C:/nf/$b || exit 1
ssh nightfoll-gpu "wsl -d Ubuntu -- bash -lc \"tr -d '\\r' < /mnt/c/nf/$b > /tmp/$b; bash /tmp/$b $*\""
