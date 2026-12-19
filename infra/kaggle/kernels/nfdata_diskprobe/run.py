"""Disk probe: find where the Kaggle scratch disk turns read-only (data kernels died at about 225 to 245 GB written)."""
import os
import subprocess
import time

OUT = "/kaggle/working/probe.log"
os.makedirs("/kaggle/working", exist_ok=True)


def log(m):
    with open(OUT, "a") as f:
        f.write(f"{time.strftime('%H:%M:%S')} {m}\n")


def sh(c):
    return subprocess.run(c, shell=True, capture_output=True, text=True).stdout.strip()


log(sh("df -h / /tmp /kaggle/working | cat; df -i /tmp | cat; mount | grep -E ' / | /tmp | /kaggle' | cat; ulimit -a | head -20"))
d = "/tmp/probe"
os.makedirs(d, exist_ok=True)
gb = 0
chunk = b"\0" * (1 << 20)
rnd = os.urandom(1 << 20)
try:
    while gb < 420:
        with open(f"{d}/big{gb}", "wb") as f:
            for i in range(10 * 1024):
                f.write(rnd if i % 3 == 0 else chunk)
            f.flush()
            os.fsync(f.fileno())
        gb += 10
        if gb % 50 == 0:
            log(f"{gb} GB written; {sh('df -h /tmp | tail -1')}")
        open(f"{d}/small", "w").write("x")
except OSError as e:
    log(f"FAILED at {gb} GB: {e!r}")
    log(sh("df -h /tmp | cat; df -i /tmp | cat; dmesg 2>&1 | tail -5"))
else:
    log(f"wrote {gb} GB without error")
subprocess.run(f"rm -rf {d}", shell=True)
n = 0
try:
    os.makedirs(d + "/s", exist_ok=True)
    while n < 1_500_000:
        with open(f"{d}/s/{n % 1000}_{n}", "w") as f:
            f.write("x")
        n += 1
except OSError as e:
    log(f"small files FAILED at {n}: {e!r}")
else:
    log(f"wrote {n} small files without error")
log(sh("df -i /tmp | cat"))
subprocess.run(f"rm -rf {d}", shell=True)
