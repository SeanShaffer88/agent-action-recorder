import json

import pytest

from agent_action_recorder import ActionRecorder
from agent_action_recorder.models import Action
from agent_action_recorder.storage import list_sessions, load_session


def test_run_records_cli_action(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="t1", agent="tester") as rec:
        result = rec.run("echo hello")
    assert result["exit_code"] == 0
    assert "hello" in result["stdout"]
    session = load_session(rec.session_path)
    assert session["meta"]["agent"] == "tester"
    assert session["meta"]["name"] == "t1"
    assert len(session["actions"]) == 1
    action = session["actions"][0]
    assert action.kind == "cli"
    assert action.details["command"] == "echo hello"
    assert action.details["exit_code"] == 0
    assert action.seq == 1


def test_run_captures_failure_and_duration(tmp_path):
    with ActionRecorder(session_dir=tmp_path) as rec:
        result = rec.run("exit 3", shell=True)
    assert result["exit_code"] == 3
    assert result["duration_ms"] >= 0
    action = load_session(rec.session_path)["actions"][0]
    assert action.details["exit_code"] == 3


def test_log_file_with_diff(tmp_path):
    target = tmp_path / "a.txt"
    with ActionRecorder(session_dir=tmp_path) as rec:
        rec.log_file(str(target), "write", before="line1\nline2\n", after="line1\nline2 changed\n")
    action = load_session(rec.session_path)["actions"][0]
    assert action.kind == "file"
    assert action.details["operation"] == "write"
    assert "-line2" in action.details["diff"]
    assert "+line2 changed" in action.details["diff"]


def test_log_file_capture_reads_disk(tmp_path):
    target = tmp_path / "b.txt"
    target.write_text("on-disk content", encoding="utf-8")
    with ActionRecorder(session_dir=tmp_path) as rec:
        rec.log_file(str(target), "write", capture=True)
    action = load_session(rec.session_path)["actions"][0]
    assert action.details["after"] == "on-disk content"


def test_log_gui_event(tmp_path):
    with ActionRecorder(session_dir=tmp_path) as rec:
        rec.log_gui("click", target="#submit-btn", coords=(10, 20))
        rec.log_gui("type", target="#search", text="hello world")
    actions = load_session(rec.session_path)["actions"]
    assert actions[0].kind == "gui"
    assert actions[0].details["target"] == "#submit-btn"
    assert actions[0].details["coords"] == [10, 20]
    assert actions[1].details["text"] == "hello world"
    assert [a.seq for a in actions] == [1, 2]


def test_log_gui_rejects_unknown_event(tmp_path):
    with ActionRecorder(session_dir=tmp_path) as rec:
        with pytest.raises(ValueError):
            rec.log_gui("teleport")


def test_redaction_of_secrets(tmp_path):
    with ActionRecorder(session_dir=tmp_path, redact=True) as rec:
        rec.log_cli("deploy --token ghp_ABCDEFGHIJKLMNOPQRST1234", stdout="api_key=supersecretvalue123")
        rec.note("plain note with password=hunter2 inside")
    actions = load_session(rec.session_path)["actions"]
    cli = actions[0]
    assert "ghp_ABCDEFGHIJKLMNOPQRST1234" not in cli.details["command"]
    assert "[REDACTED]" in cli.details["command"]
    assert "supersecretvalue123" not in cli.details["stdout"]
    assert "hunter2" not in actions[1].summary


def test_redaction_disabled(tmp_path):
    with ActionRecorder(session_dir=tmp_path, redact=False) as rec:
        rec.log_cli("echo token ghp_ABCDEFGHIJKLMNOPQRST1234")
    action = load_session(rec.session_path)["actions"][0]
    assert "ghp_ABCDEFGHIJKLMNOPQRST1234" in action.details["command"]


def test_note_action(tmp_path):
    with ActionRecorder(session_dir=tmp_path) as rec:
        rec.note("starting workflow")
    action = load_session(rec.session_path)["actions"][0]
    assert action.kind == "note"
    assert action.summary == "starting workflow"


def test_invalid_kind_rejected():
    with pytest.raises(ValueError):
        Action(kind="teleport", summary="x")


def test_session_file_is_jsonl(tmp_path):
    with ActionRecorder(session_dir=tmp_path) as rec:
        rec.note("one")
        rec.note("two")
    lines = rec.session_path.read_text(encoding="utf-8").strip().splitlines()
    assert len(lines) == 4
    assert json.loads(lines[0])["type"] == "session"
    assert json.loads(lines[1])["kind"] == "note"
    assert json.loads(lines[3])["type"] == "session_end"


def test_list_sessions(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="alpha", agent="a1") as rec:
        rec.run("echo hi")
        rec.log_gui("click", target="#x")
    sessions = list_sessions(tmp_path)
    assert len(sessions) == 1
    assert sessions[0]["name"] == "alpha"
    assert sessions[0]["action_count"] == 2
    assert sessions[0]["kinds"] == {"cli": 1, "gui": 1}
