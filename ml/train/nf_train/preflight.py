"""Pre-flight resource checks. Fail fast with a clear message instead of thrashing.

Rules from docs/architecture.md section 7: refuse if a model load would leave less than 15%
headroom; downloads need 1.5x free disk; cap every cache.
"""

from __future__ import annotations

import os
import shutil
from dataclasses import dataclass, field


class PreflightError(RuntimeError):
    pass


@dataclass
class Report:
    ok: bool = True
    lines: list[str] = field(default_factory=list)

    def add(self, ok: bool, msg: str) -> None:
        self.lines.append(("PASS " if ok else "FAIL ") + msg)
        self.ok = self.ok and ok

    def text(self) -> str:
        return "\n".join(self.lines)


def free_disk_gb(path: str) -> float:
    os.makedirs(path, exist_ok=True)
    return shutil.disk_usage(path).free / 1e9


def free_ram_gb() -> float:
    import psutil

    return psutil.virtual_memory().available / 1e9


def gpu_info() -> dict | None:
    """Return {'name', 'total_gb', 'free_gb'} for GPU 0, or None without CUDA."""
    try:
        import torch
    except ImportError:
        return None
    if not torch.cuda.is_available():
        return None
    free, total = torch.cuda.mem_get_info(0)
    return {"name": torch.cuda.get_device_name(0), "total_gb": total / 1e9, "free_gb": free / 1e9}


def estimate_lora_sft_vram_gb(params_b: float, max_pixels: int, grad_ckpt: bool = True, seq_len: int = 2600) -> float:
    """Rough bf16 LoRA SFT estimate: weights + adapter/optimizer + activations.

    Calibrated against the project notes (4B about 10 GB weights, 18 to 28 GB total
    at about 2 MP with checkpointing). It is deliberately conservative.
    """
    weights = params_b * 2.0
    adapters = 0.6
    act_per_tok = 2.2e-3 if grad_ckpt else 9e-3  # GB per token at hidden 2560 scale, rough
    activations = seq_len * act_per_tok * (params_b / 4.0) ** 0.5 * 4
    vision = 1.0 + max_pixels / 1e6 * 1.2
    return weights + adapters + activations + vision


def run(
    work_dir: str,
    *,
    min_free_disk_gb: float = 30.0,
    min_free_ram_gb: float = 4.0,
    est_vram_gb: float | None = None,
    require_cuda: bool = True,
    headroom: float = 0.15,
) -> Report:
    """Check disk, RAM and VRAM. Raises PreflightError if anything fails."""
    r = Report()
    d = free_disk_gb(work_dir)
    r.add(d >= min_free_disk_gb, f"disk free {d:.1f} GB at {work_dir} (need {min_free_disk_gb:.0f})")
    try:
        ram = free_ram_gb()
        r.add(ram >= min_free_ram_gb, f"RAM available {ram:.1f} GB (need {min_free_ram_gb:.0f})")
    except ImportError:
        r.lines.append("SKIP RAM check (psutil missing)")
    g = gpu_info()
    if g is None:
        r.add(not require_cuda, "no CUDA device found" if require_cuda else "no CUDA (CPU mode allowed)")
    else:
        usable = g["free_gb"] * (1.0 - headroom)
        r.lines.append(f"INFO GPU {g['name']} total {g['total_gb']:.1f} GB free {g['free_gb']:.1f} GB")
        if est_vram_gb is not None:
            r.add(est_vram_gb <= usable, f"VRAM estimate {est_vram_gb:.1f} GB vs usable {usable:.1f} GB")
    if not r.ok:
        raise PreflightError("pre-flight failed:\n" + r.text())
    return r


def cap_image_pixels(width: int, height: int, max_pixels: int, multiple: int = 32) -> tuple[int, int]:
    """Largest (w, h) with the same aspect, w*h <= max_pixels, both multiples of `multiple`.

    Qwen3.5 vision uses 16 px patches merged 2x2, so 32 px per image token side. Training and
    serving must use the same cap or coordinates drift.
    """
    if width <= 0 or height <= 0:
        raise ValueError("bad image size")
    scale = 1.0
    if width * height > max_pixels:
        scale = (max_pixels / (width * height)) ** 0.5
    w = max(multiple, int(width * scale) // multiple * multiple)
    h = max(multiple, int(height * scale) // multiple * multiple)
    while w * h > max_pixels and (w > multiple or h > multiple):
        if w >= h and w > multiple:
            w -= multiple
        elif h > multiple:
            h -= multiple
        else:
            break
    return w, h
