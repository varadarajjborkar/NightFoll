#!/bin/bash
# Download only the small report files (json, log) of a data kernel: ./data_meta.sh <job>  ->  ~/nightfoll-data/kaggle/nfdata_<job>/
set -e
J=$1
kaggle kernels output "$(kaggle config view | sed -n 's/.*username: *//p')/nfdata-$J" -p "$HOME/nightfoll-data/kaggle/nfdata_$J" --page-size 200 --file-pattern '(\.json|\.log)$' -o -q
find "$HOME/nightfoll-data/kaggle/nfdata_$J" -name '*.pack.json' -exec cat {} \;
