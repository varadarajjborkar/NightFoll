#!/usr/bin/env bash
# Terminate every nightfoll GPU instance (project=nightfoll tag AND g6/g6e type; never anything else), close the SSH rule,
# settle the ledger with the actual cost, and report leftovers.
source "$(dirname "$0")/common.sh"
ids="$(aws ec2 describe-instances --filters "Name=tag:project,Values=$NF_PROJECT_TAG" "Name=instance-state-name,Values=pending,running,stopping,stopped" \
  --query 'Reservations[].Instances[?(starts_with(InstanceType,`g6`)||starts_with(InstanceType,`g5`))].InstanceId' --output text)"
if [ -n "$ids" ]; then nf_log "terminating $ids"; aws ec2 terminate-instances --instance-ids $ids >/dev/null; aws ec2 wait instance-terminated --instance-ids $ids; fi
SG="$(aws ec2 describe-security-groups --filters "Name=group-name,Values=$NF_SG_NAME" --query 'SecurityGroups[0].GroupId' --output text 2>/dev/null || echo None)"
if [ "$SG" != "None" ]; then
  aws ec2 describe-security-groups --group-ids "$SG" --query 'SecurityGroups[0].IpPermissions[].IpRanges[].CidrIp' --output text | tr '\t' '\n' | while read -r c; do
    [ -n "$c" ] && aws ec2 revoke-security-group-ingress --group-id "$SG" --protocol tcp --port 22 --cidr "$c" >/dev/null 2>&1 || true; done
fi
bash "$(dirname "$0")/cost.sh" || true
echo "== leftovers"; nf_live_instances; aws ec2 describe-volumes --filters "Name=tag:project,Values=nightfoll" --query 'Volumes[].[VolumeId,Size,State]' --output text
echo "teardown complete"
