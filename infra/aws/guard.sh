#!/usr/bin/env bash
# External watchdog, runs on the controlling machine (independent of the instance-side one).
# Terminates the given instance at the deadline (or as soon as it is gone / finished), whatever the instance is doing.
#   infra/aws/guard.sh <instance-id> <deadline-minutes>      (start it with nohup, in the background)
source "$(dirname "$0")/common.sh"
IID="${1:?instance id}"; MIN="${2:?deadline minutes}"
# only ever act on an instance tagged project=nightfoll
tag="$(aws ec2 describe-instances --instance-ids "$IID" --query 'Reservations[0].Instances[0].Tags[?Key==`project`]|[0].Value' --output text)"
[ "$tag" = "$NF_PROJECT_TAG" ] || { echo "refusing: $IID is not tagged project=$NF_PROJECT_TAG"; exit 2; }
end=$(( $(date +%s) + MIN * 60 ))
nf_log "guard on $IID until $(date -r $end '+%H:%M:%S' 2>/dev/null || date -d @$end '+%H:%M:%S')"
while true; do
  st="$(aws ec2 describe-instances --instance-ids "$IID" --query 'Reservations[0].Instances[0].State.Name' --output text 2>/dev/null || echo unknown)"
  case "$st" in terminated) nf_log "instance terminated, guard done"; exit 0;; esac
  if [ "$(date +%s)" -ge "$end" ]; then
    nf_log "deadline reached, terminating $IID (state $st)"; aws ec2 terminate-instances --instance-ids "$IID" >/dev/null
    aws ec2 wait instance-terminated --instance-ids "$IID" && nf_log "terminated"; exit 0
  fi
  sleep 60
done
