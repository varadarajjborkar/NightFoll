import sys
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
sys.path.insert(0, str(HERE))


@pytest.fixture(scope="session")
def tiny_dir(tmp_path_factory):
    """A saved tiny random Qwen3.5-architecture VLM plus the real tokenizer and processor."""
    from tiny_model import build_tiny

    built = build_tiny()
    if built is None:
        pytest.skip("tiny model files unavailable (offline and not cached)")
    model, proc = built
    d = tmp_path_factory.mktemp("tiny")
    model.save_pretrained(d)
    proc.save_pretrained(d)
    return str(d)


@pytest.fixture(scope="session")
def tokenizer(tiny_dir):
    from transformers import AutoTokenizer

    return AutoTokenizer.from_pretrained(tiny_dir)


@pytest.fixture()
def ground_jsonl(tmp_path):
    """24 synthetic screenshots with one rectangle each, plus the unified JSONL."""
    import json
    import random

    from PIL import Image, ImageDraw

    rng = random.Random(0)
    rows = []
    for i in range(24):
        w, h = rng.choice([(640, 360), (800, 450), (512, 512)])
        img = Image.new("RGB", (w, h), (235, 235, 235))
        x0, y0 = rng.randint(10, w // 2), rng.randint(10, h // 2)
        x1, y1 = x0 + rng.randint(40, w // 3), y0 + rng.randint(20, h // 3)
        ImageDraw.Draw(img).rectangle([x0, y0, x1, y1], fill=(30, 90, 200))
        p = tmp_path / f"img{i}.png"
        img.save(p)
        rows.append({"id": f"g{i}", "image": str(p), "width": w, "height": h, "instruction": f"the blue button number {i}",
                     "bbox": [x0, y0, x1, y1], "platform": "macos" if i % 2 else "windows", "app": f"app{i % 6}", "source": "synthetic"})
    path = tmp_path / "ground.jsonl"
    path.write_text("\n".join(json.dumps(r) for r in rows) + "\n")
    return str(path)
