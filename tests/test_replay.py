import pytest

from agent_action_recorder import ActionRecorder
from agent_action_recorder.replay import export_markdown, format_timeline, render_replay, replay_session
from agent_action_recorder.storage import load_session, resolve_session


@pytest.fixture
def session(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="demo", agent="replayer") as rec:
        rec.run("echo first")
        rec.log_file("src/app.py", "write", before="a = 1\n", after="a = 2\n")
        rec.log_gui("click", target="#go")
        rec.run("echo second")
    return load_session(rec.session_path)


def test_dry_run_does_not_execute(session):
    result = replay_session(session["actions"], execute=False)
    cli_steps = [s for s in result.steps if s["kind"] == "cli"]
    assert len(cli_steps) == 2
    assert all(s.get("dry_run") for s in cli_steps)
    assert result.executed == 0
    assert result.skipped == 2


def test_execute_runs_cli_commands(session, tmp_path):
    result = replay_session(session["actions"], execute=True, kinds=["cli"])
    assert result.executed == 2
    assert all(s["exit_code"] == 0 for s in result.steps)
    assert "first" in result.steps[0]["stdout"]
    assert "second" in result.steps[1]["stdout"]
    assert result.ok


def test_execute_propagates_failure(tmp_path):
    with ActionRecorder(session_dir=tmp_path) as rec:
        rec.run("exit 9", shell=True)
    session = load_session(rec.session_path)
    result = replay_session(session["actions"], execute=True)
    assert result.steps[0]["exit_code"] == 9
    assert not result.ok


def test_kind_filter(session):
    result = replay_session(session["actions"], kinds=["gui"])
    assert len(result.steps) == 1
    assert result.steps[0]["kind"] == "gui"


def test_file_step_carries_diff(session):
    result = replay_session(session["actions"], kinds=["file"])
    step = result.steps[0]
    assert step["operation"] == "write"
    assert "-a = 1" in step["diff"]


def test_render_replay_markdown(session):
    result = replay_session(session["actions"], execute=False)
    text = render_replay(result, execute=False)
    assert "DRY-RUN" in text
    assert "$ echo first" in text
    assert "FILE write src/app.py" in text
    assert "GUI" in text


def test_format_timeline(session):
    text = format_timeline(session["actions"])
    assert "cli" in text and "file" in text and "gui" in text


def test_export_markdown(session, tmp_path):
    out = export_markdown(session, tmp_path / "audit.md")
    content = out.read_text(encoding="utf-8")
    assert "# Agent Action Audit Trail: demo" in content
    assert "replayer" in content
    assert "```diff" in content
    assert "$ echo first" in content or "echo first" in content


def test_resolve_session_by_id_prefix(tmp_path, session):
    sid = session["meta"]["session_id"]
    path = resolve_session(sid[:6], tmp_path)
    assert path == session["path"]


def test_resolve_session_missing(tmp_path):
    with pytest.raises(FileNotFoundError):
        resolve_session("does-not-exist", tmp_path)
