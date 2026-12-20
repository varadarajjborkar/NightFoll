import glob
import os

os.environ.setdefault("NF_BUDGET_MIN", "690")
exec(open(sorted(glob.glob("/kaggle/input/**/infra/kaggle/runner.py", recursive=True))[0]).read())
run_job("ground")
