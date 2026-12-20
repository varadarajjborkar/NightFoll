"""Convert a merged HF checkpoint to 4-bit MLX for the Mac fallback grounder (Holo-3.1-0.8B class).

    python export/to_mlx.py --merged merged/nf-ground-0.8b --out mlx/nf-ground-0.8b-4bit [--bits 4]

Run on the Mac (mlx-vlm in the export-mac extra). Training never runs on the Mac.
"""

import argparse
import subprocess
import sys


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--merged", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--bits", type=int, default=4)
    ap.add_argument("--group-size", type=int, default=64)
    a = ap.parse_args()
    cmd = [sys.executable, "-m", "mlx_vlm.convert", "--hf-path", a.merged, "--mlx-path", a.out, "-q", "--q-bits", str(a.bits), "--q-group-size", str(a.group_size)]
    print(" ".join(cmd))
    subprocess.run(cmd, check=True)


if __name__ == "__main__":
    main()
