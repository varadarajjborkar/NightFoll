"""Data job gxosatlaslinux: stub that runs ml/data/kaggle/run_gx.py from the attached dataset nightfoll-data-code."""
import glob
import subprocess
import sys

JOB = "gxosatlaslinux"
p = sorted(glob.glob("/kaggle/input/**/ml/data/kaggle/run_gx.py", recursive=True))
if not p:
    sys.exit("run_gx.py not found under /kaggle/input")
sys.exit(subprocess.run([sys.executable, p[0], JOB]).returncode)
