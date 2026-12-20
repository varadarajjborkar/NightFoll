#!/usr/bin/env bash
# Launch ONE tagged GPU instance for a job. Refuses if any nightfoll instance is already alive or the budget ledger says no.
#
#   infra/aws/launch.sh --job smoke --type g6.xlarge --max-min 90 --data-dir ~/nightfoll-data/datasets/smoke [--volume-gb 100] [--extra "text"]
#   infra/aws/launch.sh --job <name> --type g6e.xlarge --max-min 360 --allow-train ...      (needs the coordinator's go-ahead)
#
# The instance runs infra/aws/jobs/<job>.sh, syncs to s3://<bucket>/runs/<jobid>/, and shuts itself down (behaviour = terminate).
source "$(dirname "$0")/common.sh"
JOB=""; ITYPE="g6.xlarge"; MAXMIN=90; VOL=100; DATA=""; EXTRA=""; ALLOW_TRAIN=0; OVER=0; DRY=0
while [ $# -gt 0 ]; do case "$1" in
  --job) JOB="$2"; shift 2;; --type) ITYPE="$2"; shift 2;; --max-min) MAXMIN="$2"; shift 2;; --volume-gb) VOL="$2"; shift 2;;
  --data-dir) DATA="$2"; shift 2;; --extra) EXTRA="$2"; shift 2;; --allow-train) ALLOW_TRAIN=1; shift;; --over-budget) OVER=1; shift;; --dry-run) DRY=1; shift;;
  *) echo "unknown arg $1"; exit 2;; esac; done
[ -n "$JOB" ] && [ -f "$NF_ROOT/infra/aws/jobs/$JOB.sh" ] || { echo "need --job NAME with infra/aws/jobs/NAME.sh"; exit 2; }
case " $NF_ALLOWED_TYPES " in *" $ITYPE "*) ;; *) echo "instance type $ITYPE not allowed ($NF_ALLOWED_TYPES)"; exit 2;; esac
if [ "$ITYPE" = "g6e.xlarge" ] && [ $ALLOW_TRAIN -ne 1 ]; then echo "g6e.xlarge is for scheduled training runs: pass --allow-train"; exit 2; fi
[ "$MAXMIN" -le 720 ] || { echo "max-min above 720 refused"; exit 2; }

live="$(nf_live_instances)"
if [ -n "$live" ]; then echo "a nightfoll instance is already alive (quota allows one):"; echo "$live"; exit 3; fi

# budget ledger: sum of actual and committed spend so far
LEDGER="$NF_STATE_DIR/ledger.tsv"; touch "$LEDGER"
spent="$(awk -F'\t' '{s+=$5} END{printf "%.2f", s+0}' "$LEDGER")"
planned="$(awk -v p="$(nf_price "$ITYPE")" -v m="$MAXMIN" 'BEGIN{printf "%.2f", p*m/60}')"
nf_log "spent so far \$$spent, this job worst case \$$planned, budget \$$NF_BUDGET_USD"
if awk -v s="$spent" -v p="$planned" -v b="$NF_BUDGET_USD" 'BEGIN{exit !(s+p>b)}'; then
  [ $OVER -eq 1 ] || { echo "would exceed the \$$NF_BUDGET_USD budget (use --over-budget only with the user's approval)"; exit 4; }
fi
[ $DRY -eq 1 ] && { echo "dry run ok"; exit 0; }

B="$(nf_bucket)"; JOBID="$JOB-$(date -u +%Y%m%d-%H%M%S)"
aws s3api head-bucket --bucket "$B" 2>/dev/null || { echo "run infra/aws/bootstrap.sh first"; exit 5; }
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$STAGE/pkg/infra/aws" "$STAGE/pkg/ml"
cp -R "$NF_ROOT/infra/aws/instance" "$NF_ROOT/infra/aws/jobs" "$STAGE/pkg/infra/aws/"
mkdir -p "$STAGE/pkg/ml/train"
tar -C "$NF_ROOT/ml/train" --exclude '__pycache__' --exclude '.pytest_cache' --exclude '*.egg-info' -cf - . | tar -C "$STAGE/pkg/ml/train" -xf -
mkdir -p "$STAGE/pkg/spec" && cp "$NF_ROOT/spec/versions/tools.0.3.2.json" "$STAGE/pkg/spec/tools.json"
mkdir -p "$STAGE/pkg/ml/autoresearch" && cp -R "$NF_ROOT/ml/autoresearch/." "$STAGE/pkg/ml/autoresearch/" 2>/dev/null || true
# instance/ must sit at /opt/nf/instance
mv "$STAGE/pkg/infra/aws/instance" "$STAGE/pkg/instance"
mkdir -p "$STAGE/pkg/code" && mv "$STAGE/pkg/infra" "$STAGE/pkg/ml" "$STAGE/pkg/spec" "$STAGE/pkg/code/"
tar -C "$STAGE/pkg" -czf "$STAGE/code.tgz" instance code
aws s3 cp "$STAGE/code.tgz" "s3://$B/jobs/$JOBID/code.tgz" --only-show-errors
[ -n "$DATA" ] && aws s3 sync "${DATA/#\~/$HOME}" "s3://$B/jobs/$JOBID/data" --only-show-errors

UD="$STAGE/userdata.sh"
sed -e "s#@@BUCKET@@#$B#g" -e "s#@@JOBID@@#$JOBID#g" -e "s#@@JOB@@#$JOB#g" -e "s#@@MAXMIN@@#$MAXMIN#g" \
    -e "s#@@REGION@@#$AWS_DEFAULT_REGION#g" -e "s#@@ITYPE@@#$ITYPE#g" -e "s#@@EXTRA@@#$EXTRA#g" "$NF_ROOT/infra/aws/instance/userdata.sh" > "$UD"

AMI="$(aws ssm get-parameter --name /aws/service/deeplearning/ami/x86_64/base-oss-nvidia-driver-gpu-ubuntu-24.04/latest/ami-id --query Parameter.Value --output text)"
SG="$(aws ec2 describe-security-groups --filters "Name=group-name,Values=$NF_SG_NAME" --query 'SecurityGroups[0].GroupId' --output text)"
MYIP="$(curl -s https://checkip.amazonaws.com | tr -d '\n')"
aws ec2 authorize-security-group-ingress --group-id "$SG" --protocol tcp --port 22 --cidr "$MYIP/32" >/dev/null 2>&1 || true
nf_log "ami=$AMI sg=$SG type=$ITYPE max=${MAXMIN}min volume=${VOL}GB job=$JOBID"

AZS="$(aws ec2 describe-instance-type-offerings --location-type availability-zone --filters "Name=instance-type,Values=$ITYPE" --query 'InstanceTypeOfferings[].Location' --output text)"
IID=""
for az in $AZS; do
  subnet="$(aws ec2 describe-subnets --filters "Name=availability-zone,Values=$az" Name=default-for-az,Values=true --query 'Subnets[0].SubnetId' --output text)"
  [ "$subnet" = "None" ] && continue
  if IID="$(aws ec2 run-instances --image-id "$AMI" --instance-type "$ITYPE" --key-name "$NF_KEY_NAME" --security-group-ids "$SG" --subnet-id "$subnet" \
      --iam-instance-profile Name="$NF_ROLE_NAME" --instance-initiated-shutdown-behavior terminate \
      --block-device-mappings "DeviceName=/dev/sda1,Ebs={VolumeSize=$VOL,VolumeType=gp3,Iops=3000,Throughput=250,DeleteOnTermination=true,Encrypted=true}" \
      --metadata-options HttpTokens=required,HttpEndpoint=enabled --user-data "file://$UD" \
      --tag-specifications "ResourceType=instance,Tags=[{Key=project,Value=nightfoll},{Key=Name,Value=nightfoll-$JOB},{Key=job,Value=$JOBID},{Key=max_min,Value=$MAXMIN}]" \
                           "ResourceType=volume,Tags=[{Key=project,Value=nightfoll},{Key=job,Value=$JOBID}]" \
      --query 'Instances[0].InstanceId' --output text 2>"$STAGE/err")"; then break; fi
  nf_log "launch in $az failed: $(tr '\n' ' ' < "$STAGE/err" | cut -c1-200)"; IID=""
done
[ -n "$IID" ] || { echo "no capacity or launch failed in all zones"; exit 6; }
printf '%s\t%s\t%s\t%s\t%s\n' "$JOBID" "$IID" "$ITYPE" "$(date -u +%s)" "$planned" >> "$LEDGER"   # committed worst case until cost.sh settles it
echo "{\"job\":\"$JOBID\",\"instance\":\"$IID\",\"type\":\"$ITYPE\",\"bucket\":\"$B\",\"launched\":\"$(date -u +%FT%TZ)\"}" > "$NF_STATE_DIR/last_instance.json"
nf_log "launched $IID"
aws ec2 wait instance-running --instance-ids "$IID"
IP="$(aws ec2 describe-instances --instance-ids "$IID" --query 'Reservations[0].Instances[0].PublicIpAddress' --output text)"
echo "instance=$IID ip=$IP job=$JOBID"
echo "ssh -i ~/.ssh/$NF_KEY_NAME.pem ubuntu@$IP   (then: sudo tail -f /var/log/nf-job.log)"
echo "results: aws s3 ls s3://$B/runs/$JOBID/ --recursive"
