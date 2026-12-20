#!/usr/bin/env bash
# Shared settings for NightFoll AWS scripts. Source this file; do not run it.
# Account independent: nothing here names an account. The profile and region come from the environment.
#   NF_AWS_PROFILE (default: default)   NF_REGION (default: ap-south-1)   NF_BUDGET_USD (default: 70)
set -euo pipefail
export AWS_PROFILE="${NF_AWS_PROFILE:-default}"
export AWS_DEFAULT_REGION="${NF_REGION:-ap-south-1}"
export AWS_PAGER=""
NF_PROJECT_TAG="nightfoll"
NF_BUDGET_USD="${NF_BUDGET_USD:-70}"
NF_STATE_DIR="${NF_STATE_DIR:-$HOME/nightfoll-data/aws}"
NF_KEY_NAME="nightfoll-ml"
NF_SG_NAME="nightfoll-ml-sg"
NF_ROLE_NAME="nightfoll-ml-instance"
NF_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
mkdir -p "$NF_STATE_DIR"

# hourly on-demand prices in ap-south-1 (USD), used for budget checks and estimates
nf_price() { case "$1" in g6.xlarge) echo 0.966;; g5.xlarge) echo 1.208;; g6e.xlarge) echo 2.235;; *) echo 99;; esac; }
# the only instance types these scripts will ever start (one 4 vCPU GPU instance fits the quota)
NF_ALLOWED_TYPES="g6.xlarge g5.xlarge g6e.xlarge"

nf_account() { aws sts get-caller-identity --query Account --output text; }
nf_bucket() {
  local h
  h="$(nf_account | shasum -a 256 2>/dev/null | cut -c1-8 || nf_account | sha256sum | cut -c1-8)"
  echo "nightfoll-ml-${h}-${AWS_DEFAULT_REGION}"
}
nf_tags_kv() { echo "Key=project,Value=${NF_PROJECT_TAG} Key=owner,Value=nightfoll-ml"; }
nf_log() { printf '[%s] %s\n' "$(date -u +%H:%M:%S)" "$*" >&2; }
# live nightfoll GPU instances (any state except terminated); never matches other projects
nf_live_instances() {
  aws ec2 describe-instances \
    --filters "Name=tag:project,Values=${NF_PROJECT_TAG}" "Name=instance-state-name,Values=pending,running,stopping,stopped,shutting-down" \
    --query 'Reservations[].Instances[].[InstanceId,InstanceType,State.Name,LaunchTime]' --output text
}
