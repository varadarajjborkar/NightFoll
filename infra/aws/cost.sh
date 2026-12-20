#!/usr/bin/env bash
# Settle the ledger: replace each committed worst-case line by the measured cost (launch to termination, per-second billing,
# 60 s minimum) plus gp3 storage for the same period. Works on instances terminated within the last hour (EC2 keeps them listed).
source "$(dirname "$0")/common.sh"
LEDGER="$NF_STATE_DIR/ledger.tsv"; [ -f "$LEDGER" ] || exit 0
tmp="$(mktemp)"
while IFS=$'\t' read -r job iid itype epoch usd; do
  info="$(aws ec2 describe-instances --instance-ids "$iid" --query 'Reservations[0].Instances[0].[State.Name,LaunchTime,StateTransitionReason,BlockDeviceMappings[0].Ebs.VolumeId]' --output text 2>/dev/null || echo "gone")"
  state="$(echo "$info" | cut -f1)"
  if [ "$state" = "terminated" ]; then
    launch="$(echo "$info" | cut -f2)"; reason="$(echo "$info" | cut -f3)"
    end="$(echo "$reason" | sed -n 's/.*(\(.*\))/\1/p' | sed 's/ GMT//')"
    s="$(date -u -d "$launch" +%s 2>/dev/null || date -u -j -f '%Y-%m-%dT%H:%M:%S' "${launch:0:19}" +%s)"
    e="$(date -u -d "$end" +%s 2>/dev/null || date -u -j -f '%Y-%m-%d %H:%M:%S' "$end" +%s)"
    secs=$(( e - s )); [ $secs -lt 60 ] && secs=60
    cost="$(awk -v p="$(nf_price "$itype")" -v s="$secs" 'BEGIN{printf "%.3f", p*s/3600 + 100*0.0912*s/2592000}')"
    echo "settled $job $iid ${secs}s -> \$$cost" >&2
    printf '%s\t%s\t%s\t%s\t%s\n' "$job" "$iid" "$itype" "$epoch" "$cost" >> "$tmp"
  else
    printf '%s\t%s\t%s\t%s\t%s\n' "$job" "$iid" "$itype" "$epoch" "$usd" >> "$tmp"
  fi
done < "$LEDGER"
mv "$tmp" "$LEDGER"
B="$(nf_bucket)"; aws s3 cp "$LEDGER" "s3://$B/ledger.tsv" --only-show-errors 2>/dev/null || true
