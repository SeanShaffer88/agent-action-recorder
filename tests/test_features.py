import json

import pytest

from agent_action_recorder import ActionRecorder, diff_sessions
from agent_action_recorder.cli import main
from agent_action_recorder.replay import export_json
from agent_action_recorder.storage import delete_session, list_sessions, load_session, resolve_session


def _make_session(tmp_path, name, commands):
    with ActionRecorder(session_dir=tmp_path, session_name=name, agent="diff-agent") as rec:
        for cmd in commands:
            rec.run(cmd, shell=True)
    return rec.session_path


def test_diff_identical_sessions(tmp_path, capsys):
    p1 = _make_session(tmp_path, "run1", ["echo same"])
    p2 = _make_session(tmp_path, "run2", ["echo same"])
    assert main(["diff", "run1", "run2", "--dir", str(tmp_path)]) == 0
    out = capsys.readouterr().out
    assert "identical" in out


def test_diff_detects_changes(tmp_path, capsys):
    _make_session(tmp_path, "good", ["echo ok", "echo done"])
    _make_session(tmp_path, "bad", ["echo ok", "exit 1", "echo extra"])
    assert main(["diff", "good", "bad", "--dir", str(tmp_path)]) == 1
    out = capsys.readouterr().out
    assert "CLI failures: A=0  B=1" in out
    assert "Only in B" in out
    assert "echo extra" in out


def test_diff_sessions_api(tmp_path):
    p1 = _make_session(tmp_path, "a", ["echo x"])
    p2 = _make_session(tmp_path, "b", ["echo y"])
    result = diff_sessions(load_session(p1), load_session(p2))
    assert not result["identical"]
    assert result["changed"][0]["a"] == "$ echo x"
    assert result["changed"][0]["b"] == "$ echo y"
    assert result["a"]["kinds"] == {"cli": 1}


def test_delete_session(tmp_path):
    path = _make_session(tmp_path, "todelete", ["echo bye"])
    assert path.exists()
    deleted = delete_session("todelete", tmp_path)
    assert deleted == path
    assert not path.exists()
    with pytest.raises(FileNotFoundError):
        resolve_session("todelete", tmp_path)


def test_cli_delete_requires_yes(tmp_path, capsys):
    _make_session(tmp_path, "keepme", ["echo hi"])
    assert main(["delete", "keepme", "--dir", str(tmp_path)]) == 2
    assert "--yes" in capsys.readouterr().err
    assert main(["delete", "keepme", "--dir", str(tmp_path), "--yes"]) == 0
    assert "Deleted" in capsys.readouterr().out
    assert list_sessions(tmp_path) == []


def test_list_filters(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="agent1-run", agent="alpha") as rec:
        rec.run("echo hi")
    with ActionRecorder(session_dir=tmp_path, session_name="agent2-run", agent="beta") as rec:
        rec.log_gui("click", target="#x")
    assert len(list_sessions(tmp_path, agent="alpha")) == 1
    assert len(list_sessions(tmp_path, agent="beta")) == 1
    assert len(list_sessions(tmp_path, kind="gui")) == 1
    assert len(list_sessions(tmp_path, kind="cli")) == 1
    assert len(list_sessions(tmp_path, agent="alpha", kind="gui")) == 0
    assert len(list_sessions(tmp_path)) == 2


def test_cli_list_filters(tmp_path, capsys):
    with ActionRecorder(session_dir=tmp_path, session_name="f1", agent="alpha") as rec:
        rec.run("echo hi")
    main(["list", "--dir", str(tmp_path), "--agent", "nobody"])
    assert "No sessions found" in capsys.readouterr().out
    main(["list", "--dir", str(tmp_path), "--agent", "alpha"])
    assert "f1" in capsys.readouterr().out


def test_show_json(tmp_path, capsys):
    _make_session(tmp_path, "jsonshow", ["echo json-out"])
    assert main(["show", "jsonshow", "--dir", str(tmp_path), "--json"]) == 0
    payload = json.loads(capsys.readouterr().out)
    assert payload["meta"]["name"] == "jsonshow"
    assert payload["actions"][0]["kind"] == "cli"
    assert payload["actions"][0]["details"]["command"] == "echo json-out"


def test_export_json(tmp_path):
    path = _make_session(tmp_path, "jsonexp", ["echo exp"])
    session = load_session(path)
    out = export_json(session, tmp_path / "out.json")
    payload = json.loads(out.read_text(encoding="utf-8"))
    assert payload["meta"]["name"] == "jsonexp"
    assert payload["actions"][0]["summary"] == "$ echo exp"


def test_cli_export_json(tmp_path, capsys):
    _make_session(tmp_path, "cj", ["echo cje"])
    out_file = tmp_path / "c.json"
    assert main(["export", "cj", "--dir", str(tmp_path), "--format", "json", "-o", str(out_file)]) == 0
    assert json.loads(out_file.read_text(encoding="utf-8"))["meta"]["name"] == "cj"
