#!/usr/bin/env bash
# What is alive, what has been spent, and the latest job state. Safe to run any time.
source "$(dirname "$0")/common.sh"
echo "== nightfoll instances (any state except terminated)"; nf_live_instances || true
echo "== all instances by project tag (for awareness, other projects are never touched)"
aws ec2 describe-instances --filters "Name=instance-state-name,Values=pending,running,stopping,stopped" \
  --query 'Reservations[].Instances[].[InstanceId,InstanceType,State.Name,Tags[?Key==`project`]|[0].Value]' --output text
echo "== volumes tagged nightfoll"; aws ec2 describe-volumes --filters "Name=tag:project,Values=nightfoll" --query 'Volumes[].[VolumeId,Size,State]' --output text
echo "== ledger (job, instance, type, launch_epoch, usd)"; cat "$NF_STATE_DIR/ledger.tsv" 2>/dev/null || true
awk -F'\t' '{s+=$5} END{printf "total committed or spent: $%.2f of $'"$NF_BUDGET_USD"'\n", s+0}' "$NF_STATE_DIR/ledger.tsv" 2>/dev/null || true
if [ -f "$NF_STATE_DIR/last_instance.json" ]; then
  B="$(nf_bucket)"; J="$(python3 -c "import json;print(json.load(open('$NF_STATE_DIR/last_instance.json'))['job'])")"
  echo "== last job $J"; aws s3 cp "s3://$B/runs/$J/out/steps.tsv" - 2>/dev/null || echo "(no steps.tsv yet)"
fi
