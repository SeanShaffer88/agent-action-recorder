import json
import time
from datetime import datetime, timedelta, timezone
from pathlib import Path

from agent_action_recorder import ActionRecorder, FileWatcher
from agent_action_recorder.cli import main
from agent_action_recorder.storage import list_sessions, load_session, prune_sessions


def test_watcher_detects_create_write_delete(tmp_path):
    watch_root = tmp_path / "tree"
    watch_root.mkdir()
    with ActionRecorder(session_dir=tmp_path / "sessions") as rec:
        watcher = FileWatcher(rec, watch_root)
        watcher.snapshot()
        assert watcher.poll_once() == []

        f = watch_root / "a.txt"
        f.write_text("one", encoding="utf-8")
        assert watcher.record_changes() == [("a.txt", "create")]
        assert watcher.poll_once() == []

        time.sleep(0.01)
        f.write_text("one two", encoding="utf-8")
        assert watcher.record_changes() == [("a.txt", "write")]

        f.unlink()
        assert watcher.record_changes() == [("a.txt", "delete")]

        recorded = load_session(rec.session_path)["actions"]
        assert [a.details["operation"] for a in recorded] == ["create", "write", "delete"]
        assert all(a.kind == "file" for a in recorded)


def test_watcher_record_changes_logs_to_recorder(tmp_path):
    watch_root = tmp_path / "tree2"
    watch_root.mkdir()
    (watch_root / "x.py").write_text("print(1)\n", encoding="utf-8")
    with ActionRecorder(session_dir=tmp_path / "sessions2") as rec:
        watcher = FileWatcher(rec, watch_root)
        watcher.snapshot()
        (watch_root / "x.py").write_text("print(2)\n", encoding="utf-8")
        (watch_root / "new.txt").write_text("hi", encoding="utf-8")
        changes = watcher.record_changes()
    assert sorted(changes) == [("new.txt", "create"), ("x.py", "write")]
    actions = load_session(rec.session_path)["actions"]
    assert len(actions) == 2


def test_watcher_ignores_git_and_pycache(tmp_path):
    watch_root = tmp_path / "tree3"
    (watch_root / ".git").mkdir(parents=True)
    (watch_root / "__pycache__").mkdir()
    with ActionRecorder(session_dir=tmp_path / "sessions3") as rec:
        watcher = FileWatcher(rec, watch_root)
        watcher.snapshot()
        (watch_root / ".git" / "HEAD").write_text("ref", encoding="utf-8")
        (watch_root / "__pycache__" / "m.cpython-312.pyc").write_bytes(b"x")
        assert watcher.poll_once() == []


def _make_session_with_age(tmp_path, name, age_days):
    with ActionRecorder(session_dir=tmp_path, session_name=name) as rec:
        rec.note("x")
    lines = rec.session_path.read_text(encoding="utf-8").splitlines()
    header = json.loads(lines[0])
    old = (datetime.now(timezone.utc) - timedelta(days=age_days)).isoformat(timespec="milliseconds")
    header["started_at"] = old
    lines[0] = json.dumps(header)
    rec.session_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return rec.session_path


def test_prune_dry_run_and_execute(tmp_path):
    _make_session_with_age(tmp_path, "old", 90)
    _make_session_with_age(tmp_path, "recent", 1)
    dry = prune_sessions(tmp_path, days=30, dry_run=True)
    assert len(dry["pruned"]) == 1 and "old" in dry["pruned"][0]
    assert len(dry["kept"]) == 1
    assert len(list_sessions(tmp_path)) == 2

    real = prune_sessions(tmp_path, days=30, dry_run=False)
    assert len(real["pruned"]) == 1
    assert len(list_sessions(tmp_path)) == 1
    assert list_sessions(tmp_path)[0]["name"] == "recent"


def test_cli_prune(tmp_path, capsys):
    _make_session_with_age(tmp_path, "ancient", 365)
    assert main(["prune", "--dir", str(tmp_path), "--days", "30"]) == 0
    captured = capsys.readouterr()
    assert "would prune" in captured.out and "ancient" in captured.out
    assert "--yes" in captured.err
    assert len(list_sessions(tmp_path)) == 1
    assert main(["prune", "--dir", str(tmp_path), "--days", "30", "--yes"]) == 0
    assert "pruned" in capsys.readouterr().out
    assert list_sessions(tmp_path) == []


def test_replay_seq_range(tmp_path, capsys):
    with ActionRecorder(session_dir=tmp_path, session_name="range") as rec:
        rec.run("echo one")
        rec.run("echo two")
        rec.run("echo three")
    assert main(["replay", "range", "--dir", str(tmp_path), "--from", "2", "--to", "2", "--execute"]) == 0
    out = capsys.readouterr().out
    assert "1 step(s)" in out
    assert "echo two" in out
    assert "echo one" not in out and "echo three" not in out
