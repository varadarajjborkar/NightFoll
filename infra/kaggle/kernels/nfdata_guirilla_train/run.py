"""Data job guirilla_train: stub that runs ml/data/kaggle/run_job.py from the attached dataset nightfoll-data-code."""
import glob
import subprocess
import sys

JOB = "guirilla_train"
p = sorted(glob.glob("/kaggle/input/**/ml/data/kaggle/run_job.py", recursive=True))
if not p:
    sys.exit("run_job.py not found under /kaggle/input")
sys.exit(subprocess.run([sys.executable, p[0], JOB]).returncode)
