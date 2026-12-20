#!/usr/bin/env bash
# Sync results (adapters, metrics, exports, logs) to S3. Never uploads datasets, HF cache or intermediate checkpoints.
source /opt/nf/job.env
export AWS_DEFAULT_REGION=$NF_REGION
dst="s3://$NF_BUCKET/runs/$NF_JOB_ID"
mkdir -p /opt/nf/out
cp -f /var/log/nf-userdata.log /var/log/nf-job.log /opt/nf/out/ 2>/dev/null
if [ -d /opt/nf/data/runs ]; then
  aws s3 sync /opt/nf/data/runs "$dst/runs" --only-show-errors \
    --exclude "*" --include "*/adapter/*" --include "*/metrics.json" --include "*/keep_ids.txt" --include "*/results*.json" \
    --include "*/trainer_state.json" --include "*.tsv"
fi
aws s3 sync /opt/nf/out "$dst/out" --only-show-errors
echo "synced $(date -u +%FT%TZ)" > /opt/nf/last_sync
