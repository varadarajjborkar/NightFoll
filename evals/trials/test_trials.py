import json
import os
import sys
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import run_trials as R  # noqa: E402
from checks import ACTIONS, CHECKS  # noqa: E402

MOCK_EXEC = f"{sys.executable} {HERE / 'mock_executor.py'}"


@pytest.fixture
def state(tmp_path, monkeypatch):
    p = tmp_path / "state.json"
    p.write_text(json.dumps({"volume": 50, "dark": "False", "muted": "False"}))
    monkeypatch.setenv("NF_MOCK_STATE", str(p))
    return p


def test_task_files_wellformed():
    for plat in ("macos", "windows", "mock"):
        d = json.loads((HERE / "tasks" / f"{plat}.json").read_text())
        ids = [t["id"] for t in d["tasks"]]
        assert len(ids) == len(set(ids))
        for t in d["tasks"]:
            assert t["platform"] == plat and t["request"] and t["calls"]
            for v in t["verify"]:
                assert plat in CHECKS[v["check"]], (t["id"], v["check"])
            for st in t["setup"] + t["cleanup"]:
                if "action" in st:
                    assert plat in ACTIONS[st["action"]], (t["id"], st["action"])
                if "capture" in st:
                    assert plat in CHECKS[st["capture"]]
            assert t["verify"] or t.get("verify_manual"), t["id"]


def test_user_trial_coverage():
    d = json.loads((HERE / "tasks" / "macos.json").read_text())["tasks"]
    reqs = " | ".join(t["request"] for t in d)
    for needle in ("open calculator", "camera", "dark mode", "wifi", "bluetooth", "settings", "tab", "volume", "dock", "close that tab"):
        assert needle in reqs, needle


def test_formatting_and_expr():
    env = {"vol0": 60, "workdir": "/tmp/x"}
    assert R.subst("$workdir/dock.plist", env) == "/tmp/x/dock.plist"
    assert R.eval_expected("$vol0-20", env) == 40
    assert R.eval_expected("$vol0+5", env) == 65
    cmd = R.FMT.format(ACTIONS["dock_restore"]["macos"], file=R.subst("$workdir/dock.plist", env))
    assert "/tmp/x/dock.plist" in cmd
    assert "-e 'set volume output volume 5'" in R.FMT.format(ACTIONS["set_volume"]["macos"], value=5)
    assert R.FMT.format(ACTIONS["set_volume"]["windows"], value=5).endswith("[Audio]::Set(5)")
    assert R.tostr(True) == "true"


def test_compare_ops():
    assert R.compare("approx", 41, 40, 3) and not R.compare("approx", 50, 40, 3)
    assert R.compare("contains", ["Safari", "Calculator"], "calculator")
    assert R.compare("not_contains", ["Safari"], "Calculator")
    assert R.compare("contains", "System Settings: Bluetooth", "Bluetooth")


def test_read_check_with_injected_shell():
    sh = R.Shell("macos", runner=lambda cmd: (0, "42"))
    assert R.read_check(sh, "volume", {}, {}) == 42
    bad = R.Shell("macos", runner=lambda cmd: (1, "boom"))
    with pytest.raises(R.Unverifiable):
        R.read_check(bad, "volume", {}, {})
    with pytest.raises(R.Unverifiable):
        R.read_check(R.Shell("macos", runner=lambda c: (0, "")), "muted", {}, {})


def test_mock_run_auto(state, tmp_path):
    out = tmp_path / "r.json"
    rc = R.main(["--platform", "mock", "--exec", MOCK_EXEC, "--settle", "0", "--out", str(out)])
    rep = json.loads(out.read_text())
    st = {r["id"]: r["status"] for r in rep["results"]}
    assert st["x01.volume"] == "pass"
    assert st["x02.dark"] == "pass"
    assert st["x03.fail"] == "fail"  # executor said ok, real state disagrees
    assert st["x04.error"] == "executor_error"
    assert rc == 1
    assert rep["results"][0]["executor"][0]["latency_s"] >= 0


def test_mock_run_human(state, tmp_path, monkeypatch):
    monkeypatch.setattr("builtins.input", lambda prompt="": "")
    out = tmp_path / "r.json"
    # human mode never calls the executor, so state stays at setup values: x01 setup sets 60, expects 40 -> fail
    rc = R.main(["--platform", "mock", "--mode", "human", "--task", "x01.volume", "--settle", "0", "--out", str(out)])
    rep = json.loads(out.read_text())
    assert rep["results"][0]["status"] == "fail" and rc == 1
    # a human who changes state in between: simulate by patching input to edit the state file
    def speak(prompt=""):
        d = json.loads(state.read_text())
        d["volume"] = 40
        state.write_text(json.dumps(d))
        return ""
    monkeypatch.setattr("builtins.input", speak)
    R.main(["--platform", "mock", "--mode", "human", "--task", "x01.volume", "--settle", "0", "--out", str(out)])
    assert json.loads(out.read_text())["results"][0]["status"] == "pass"


def test_real_platform_requires_flag(capsys):
    assert R.main(["--platform", "macos", "--exec", "true"]) == 2
    assert "allow-real" in capsys.readouterr().err


def test_list_does_not_execute(capsys):
    assert R.main(["--platform", "macos", "--list"]) == 0
    assert "m05.volume_down" in capsys.readouterr().out


def _rpc(env, name, args):
    import subprocess
    reqs = [{"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}}]
    out = subprocess.run([sys.executable, str(HERE / "mock_executor.py")], input="\n".join(json.dumps(r) for r in reqs) + "\n",
                         capture_output=True, text=True, env={**os.environ, **env}, check=True).stdout
    return json.loads(out.splitlines()[0])["result"]["structuredContent"]


def test_mock_getter_and_dry_run_result_field(state):
    env = {"NF_MOCK_STATE": str(state)}
    got = _rpc(env, "display_get_dark_mode", {})
    assert got["ok"] is True and got["dark_mode"] is False and "dry_run" not in got
    dry = _rpc({**env, "NF_EXEC_DRY_RUN": "1"}, "display_set_dark_mode", {"enabled": True})
    assert dry["ok"] is True and dry["dry_run"] is True
    assert json.loads(state.read_text())["dark"] == "False", "dry-run must not change state"
    live = _rpc(env, "display_set_dark_mode", {"enabled": True})
    assert "dry_run" not in live and json.loads(state.read_text())["dark"] == "True"
