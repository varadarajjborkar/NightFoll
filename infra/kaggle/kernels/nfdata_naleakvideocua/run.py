"""Data job naleakvideocua: stub that runs ml/data/kaggle/run_na.py from the attached dataset nightfoll-data-code."""
import glob
import subprocess
import sys

JOB = "naleakvideocua"
p = sorted(glob.glob("/kaggle/input/**/ml/data/kaggle/run_na.py", recursive=True))
if not p:
    sys.exit("run_na.py not found under /kaggle/input")
sys.exit(subprocess.run([sys.executable, p[0], JOB]).returncode)
