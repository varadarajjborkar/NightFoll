#!/usr/bin/env bash
# Entry point on the instance: set up, run jobs/<NF_JOB>.sh, mark DONE (the watchdog then syncs and shuts down).
source /opt/nf/job.env
export AWS_DEFAULT_REGION=$NF_REGION HF_HOME=/opt/nf/hf PATH=/root/.local/bin:$PATH
mkdir -p /opt/nf/data /opt/nf/out
# HF read token from SSM Parameter Store (SecureString, readable only by the instance role); never written to disk or logs
export HF_TOKEN="$(aws ssm get-parameter --name /nightfoll/hf-token --with-decryption --query Parameter.Value --output text 2>/dev/null || true)"
[ -n "$HF_TOKEN" ] && export HUGGING_FACE_HUB_TOKEN="$HF_TOKEN" || echo "no HF token available, using anonymous access"
ln -sfn /opt/nf/data /root/nightfoll-data
STEPS=/opt/nf/out/steps.tsv
printf 'step\tstatus\tseconds\n' > $STEPS
# run a step, log time and status, never abort the whole job on one failure unless FATAL=1
step() {
  local name="$1"; shift
  local t0=$(date +%s)
  echo "=== STEP $name: $*"
  "$@"
  local rc=$?
  printf '%s\t%s\t%s\n' "$name" "$([ $rc -eq 0 ] && echo ok || echo "fail($rc)")" "$(( $(date +%s) - t0 ))" >> $STEPS
  if [ $rc -ne 0 ] && [ "${FATAL:-0}" = "1" ]; then echo "fatal step failed: $name"; touch /opt/nf/DONE; exit $rc; fi
  return 0
}
export -f step 2>/dev/null || true
nvidia-smi | tee /opt/nf/out/nvidia-smi.txt
df -h /opt/nf | tee -a /opt/nf/out/nvidia-smi.txt
FATAL=1 step env_setup bash /opt/nf/instance/env_setup.sh
. /opt/nf/venv/bin/activate
cd /opt/nf/code/ml/train
source /opt/nf/code/infra/aws/jobs/${NF_JOB}.sh
touch /opt/nf/DONE
