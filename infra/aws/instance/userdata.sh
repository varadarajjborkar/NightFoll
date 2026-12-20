#!/bin/bash
# cloud-init user data (rendered by launch.sh: @@VARS@@ are replaced). Kept tiny; everything else comes from S3.
exec > /var/log/nf-userdata.log 2>&1
set -x
mkdir -p /opt/nf/out && cd /opt/nf
cat > job.env <<EOF
NF_BUCKET=@@BUCKET@@
NF_JOB_ID=@@JOBID@@
NF_JOB=@@JOB@@
NF_MAX_MIN=@@MAXMIN@@
NF_REGION=@@REGION@@
NF_ITYPE=@@ITYPE@@
NF_EXTRA="@@EXTRA@@"
EOF
# hard cap, independent of everything else (instance-initiated shutdown behaviour is terminate)
shutdown -h +@@MAXMIN@@ "nightfoll hard cap"
export AWS_DEFAULT_REGION=@@REGION@@
if ! command -v aws >/dev/null; then snap install aws-cli --classic; fi
aws s3 cp s3://@@BUCKET@@/jobs/@@JOBID@@/code.tgz /opt/nf/code.tgz && tar xzf /opt/nf/code.tgz -C /opt/nf
cat > /etc/systemd/system/nf-watchdog.service <<EOF
[Unit]
Description=nightfoll watchdog
[Service]
ExecStart=/bin/bash /opt/nf/instance/watchdog.sh
Restart=always
[Install]
WantedBy=multi-user.target
EOF
systemctl daemon-reload && systemctl enable --now nf-watchdog.service
nohup bash /opt/nf/instance/run_job.sh > /var/log/nf-job.log 2>&1 &
