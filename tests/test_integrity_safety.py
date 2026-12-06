import json

import pytest

from agent_action_recorder import ActionRecorder
from agent_action_recorder.cli import main
from agent_action_recorder.replay import DangerousCommandError, is_dangerous, replay_session
from agent_action_recorder.storage import load_session, verify_session


def test_integrity_chain_valid(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="chain") as rec:
        rec.run("echo one")
        rec.log_gui("click", target="#a")
        rec.note("done")
    result = verify_session(rec.session_path)
    assert result["valid"] is True
    assert result["legacy"] is False
    assert result["records"] == 5
    lines = [json.loads(line) for line in rec.session_path.read_text().splitlines() if line.strip()]
    assert all("integrity" in r for r in lines)


def test_integrity_tamper_detected(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="tamper") as rec:
        rec.run("echo original")
        rec.run("echo second")
    lines = rec.session_path.read_text().splitlines()
    record = json.loads(lines[1])
    record["details"]["stdout"] = "tampered"
    lines[1] = json.dumps(record)
    rec.session_path.write_text("\n".join(lines) + "\n")
    result = verify_session(rec.session_path)
    assert result["valid"] is False
    assert result["mismatches"]


def test_integrity_legacy_session_unverifiable(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="legacy") as rec:
        rec.note("hi")
    lines = [line for line in rec.session_path.read_text().splitlines() if line.strip()]
    stripped = []
    for line in lines:
        record = json.loads(line)
        record.pop("integrity", None)
        stripped.append(json.dumps(record))
    rec.session_path.write_text("\n".join(stripped) + "\n")
    result = verify_session(rec.session_path)
    assert result["valid"] is True
    assert result["legacy"] is True


def test_cli_verify(tmp_path, capsys):
    with ActionRecorder(session_dir=tmp_path, session_name="v") as rec:
        rec.run("echo v")
    assert main(["verify", "v", "--dir", str(tmp_path)]) == 0
    assert "integrity chain valid" in capsys.readouterr().out


@pytest.mark.parametrize("cmd", [
    "rm -rf /",
    "rm -rf ~",
    "rm -fr /home/user",
    "rm -rf /tmp/evil",
    "mkfs.ext4 /dev/sda1",
    "dd if=/dev/zero of=/dev/sda",
    "shutdown now",
    ":(){ :|:& };:",
    "chmod -R 777 /",
    "reboot",
])
def test_dangerous_commands_flagged(cmd):
    assert is_dangerous(cmd)


@pytest.mark.parametrize("cmd", [
    "echo hi",
    "rm -rf ./build",
    "rm build/output.txt",
    "pytest -q",
    "git push origin main",
    "mkfs2pdf doc.tex",
    "echo $HOME",
])
def test_benign_commands_allowed(cmd):
    assert not is_dangerous(cmd)


def test_replay_execute_blocks_dangerous(tmp_path, capsys):
    with ActionRecorder(session_dir=tmp_path, session_name="danger") as rec:
        rec.log_cli("rm -rf /", exit_code=0)
        rec.log_cli("echo safe", exit_code=0)
    session = load_session(rec.session_path)
    result = replay_session(session["actions"], execute=True)
    assert len(result.blocked) == 1
    assert result.executed == 1
    assert result.steps[0]["blocked"] is True

    assert main(["replay", "danger", "--dir", str(tmp_path), "--execute"]) == 3
    out = capsys.readouterr().out
    assert "BLOCKED" in out
    assert "rm -rf /" in out
    assert "echo safe" in out


def test_run_blocks_dangerous_by_default(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="runblock") as rec, pytest.raises(DangerousCommandError):
        rec.run("rm -rf /")
    actions = load_session(rec.session_path)["actions"]
    assert actions[0].kind == "cli"
    assert actions[0].details["blocked"] is True
    assert actions[0].details["exit_code"] is None


def test_cli_run_blocks_dangerous(tmp_path, capsys):
    assert main(["run", "rm -rf /", "--dir", str(tmp_path), "--name", "cli-block"]) == 3
    captured = capsys.readouterr()
    assert "blocked" in captured.err
