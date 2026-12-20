import sys
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
TRAIN = HERE.parents[1] / "train"
sys.path.insert(0, str(TRAIN))
sys.path.insert(0, str(TRAIN / "tests"))
sys.path.insert(0, str(HERE.parent))


@pytest.fixture(scope="session")
def tiny_dir(tmp_path_factory):
    from tiny_model import build_tiny

    built = build_tiny()
    if built is None:
        pytest.skip("tiny model files unavailable (offline and not cached)")
    model, proc = built
    d = tmp_path_factory.mktemp("tiny")
    model.save_pretrained(d)
    proc.save_pretrained(d)
    return str(d)
