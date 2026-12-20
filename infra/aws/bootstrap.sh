#!/usr/bin/env bash
# One-time (idempotent) creation of the free-tier plumbing: S3 bucket with lifecycle, IAM instance profile, security group, key pair.
# Everything is tagged project=nightfoll. Creates nothing that costs money while idle.
source "$(dirname "$0")/common.sh"
B="$(nf_bucket)"
nf_log "profile=$AWS_PROFILE region=$AWS_DEFAULT_REGION bucket=$B"

if ! aws s3api head-bucket --bucket "$B" 2>/dev/null; then
  aws s3api create-bucket --bucket "$B" --create-bucket-configuration "LocationConstraint=$AWS_DEFAULT_REGION" >/dev/null
  nf_log "created bucket"
fi
aws s3api put-public-access-block --bucket "$B" --public-access-block-configuration BlockPublicAcls=true,IgnorePublicAcls=true,BlockPublicPolicy=true,RestrictPublicBuckets=true
aws s3api put-bucket-encryption --bucket "$B" --server-side-encryption-configuration '{"Rules":[{"ApplyServerSideEncryptionByDefault":{"SSEAlgorithm":"AES256"}}]}'
aws s3api put-bucket-tagging --bucket "$B" --tagging 'TagSet=[{Key=project,Value=nightfoll}]'
aws s3api put-bucket-lifecycle-configuration --bucket "$B" --lifecycle-configuration '{
 "Rules":[
  {"ID":"expire-scratch-14d","Status":"Enabled","Filter":{"Prefix":"scratch/"},"Expiration":{"Days":14}},
  {"ID":"expire-job-staging-14d","Status":"Enabled","Filter":{"Prefix":"jobs/"},"Expiration":{"Days":14}},
  {"ID":"abort-multipart-3d","Status":"Enabled","Filter":{"Prefix":""},"AbortIncompleteMultipartUpload":{"DaysAfterInitiation":3}}
 ]}'

# IAM role for the instance: read/write only this bucket
if ! aws iam get-role --role-name "$NF_ROLE_NAME" >/dev/null 2>&1; then
  aws iam create-role --role-name "$NF_ROLE_NAME" --tags Key=project,Value=nightfoll \
    --assume-role-policy-document '{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"Service":"ec2.amazonaws.com"},"Action":"sts:AssumeRole"}]}' >/dev/null
fi
aws iam put-role-policy --role-name "$NF_ROLE_NAME" --policy-name nightfoll-bucket --policy-document "{
 \"Version\":\"2012-10-17\",\"Statement\":[
  {\"Effect\":\"Allow\",\"Action\":[\"s3:ListBucket\",\"s3:GetBucketLocation\"],\"Resource\":\"arn:aws:s3:::$B\"},
  {\"Effect\":\"Allow\",\"Action\":[\"s3:GetObject\",\"s3:PutObject\",\"s3:DeleteObject\",\"s3:AbortMultipartUpload\"],\"Resource\":\"arn:aws:s3:::$B/*\"},
  {\"Effect\":\"Allow\",\"Action\":[\"ssm:GetParameter\"],\"Resource\":\"arn:aws:ssm:$AWS_DEFAULT_REGION:*:parameter/nightfoll/*\"}]}"
if ! aws iam get-instance-profile --instance-profile-name "$NF_ROLE_NAME" >/dev/null 2>&1; then
  aws iam create-instance-profile --instance-profile-name "$NF_ROLE_NAME" --tags Key=project,Value=nightfoll >/dev/null
  aws iam add-role-to-instance-profile --instance-profile-name "$NF_ROLE_NAME" --role-name "$NF_ROLE_NAME"
  sleep 10
fi

# security group in the default VPC, no inbound rules by default (launch.sh opens SSH to the caller's IP only)
VPC="$(aws ec2 describe-vpcs --filters Name=isDefault,Values=true --query 'Vpcs[0].VpcId' --output text)"
SG="$(aws ec2 describe-security-groups --filters "Name=group-name,Values=$NF_SG_NAME" "Name=vpc-id,Values=$VPC" --query 'SecurityGroups[0].GroupId' --output text)"
if [ "$SG" = "None" ]; then
  SG="$(aws ec2 create-security-group --group-name "$NF_SG_NAME" --description "nightfoll ml instances, ssh from caller ip only" --vpc-id "$VPC" \
        --tag-specifications "ResourceType=security-group,Tags=[{Key=project,Value=nightfoll}]" --query GroupId --output text)"
  nf_log "created security group $SG"
fi
# key pair (private key stays in ~/.ssh, never in git)
if ! aws ec2 describe-key-pairs --key-names "$NF_KEY_NAME" >/dev/null 2>&1; then
  umask 077
  aws ec2 create-key-pair --key-name "$NF_KEY_NAME" --tag-specifications "ResourceType=key-pair,Tags=[{Key=project,Value=nightfoll}]" --query KeyMaterial --output text > "$HOME/.ssh/$NF_KEY_NAME.pem"
  chmod 600 "$HOME/.ssh/$NF_KEY_NAME.pem"
  nf_log "created key pair, private key at ~/.ssh/$NF_KEY_NAME.pem"
fi
echo "bucket=$B sg=$SG vpc=$VPC" | tee "$NF_STATE_DIR/bootstrap.env"
