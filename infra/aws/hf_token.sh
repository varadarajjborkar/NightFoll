#!/usr/bin/env bash
# Put or remove the Hugging Face read token as an SSM SecureString (/nightfoll/hf-token) for the GPU instances.
#   infra/aws/hf_token.sh put      read it from the macOS Keychain (service nightfoll-hf-token), never echoed, never in argv
#   infra/aws/hf_token.sh delete
# The instance role may read only /nightfoll/*. The token never enters git, logs or user data.
source "$(dirname "$0")/common.sh"
case "${1:-}" in
  put)
    tmp="$(mktemp)"; chmod 600 "$tmp"; trap 'rm -f "$tmp"' EXIT
    security find-generic-password -s nightfoll-hf-token -w > "$tmp" || { echo "no Keychain item nightfoll-hf-token"; exit 2; }
    aws ssm put-parameter --name /nightfoll/hf-token --type SecureString --overwrite --value "file://$tmp" --tags Key=project,Value=nightfoll >/dev/null 2>&1 \
      || { aws ssm put-parameter --name /nightfoll/hf-token --type SecureString --overwrite --value "file://$tmp" >/dev/null && aws ssm add-tags-to-resource --resource-type Parameter --resource-id /nightfoll/hf-token --tags Key=project,Value=nightfoll; }
    nf_log "stored /nightfoll/hf-token";;
  delete) aws ssm delete-parameter --name /nightfoll/hf-token && nf_log "deleted /nightfoll/hf-token";;
  *) echo "usage: hf_token.sh put|delete"; exit 2;;
esac
