import json

import pytest

from agent_action_recorder import ActionRecorder
from agent_action_recorder.cli import main
from agent_action_recorder.replay import export_html
from agent_action_recorder.storage import list_sessions, load_session, session_stats


def test_session_end_marker_written(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="endmark") as rec:
        rec.run("echo hi")
        rec.note("done")
    lines = [json.loads(l) for l in rec.session_path.read_text().splitlines() if l.strip()]
    assert lines[0]["type"] == "session"
    assert lines[-1]["type"] == "session_end"
    assert lines[-1]["action_count"] == 2
    assert lines[-1]["session_id"] == lines[0]["session_id"]
    assert lines[-1]["ended_at"]


def test_load_session_surfaces_end_marker(tmp_path):
    with ActionRecorder(session_dir=tmp_path) as rec:
        rec.note("x")
    session = load_session(rec.session_path)
    assert session["meta"]["ended_at"]
    assert session["meta"]["recorded_action_count"] == 1
    assert len(session["actions"]) == 1


def test_list_sessions_uses_end_marker(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="lm") as rec:
        rec.note("x")
    sessions = list_sessions(tmp_path)
    assert sessions[0]["ended_at"]


def test_session_stats_aggregates(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="s1", agent="a") as rec:
        rec.run("echo ok")
        rec.run("exit 1", shell=True)
        rec.log_gui("click", target="#b")
    with ActionRecorder(session_dir=tmp_path, session_name="s2", agent="a") as rec:
        rec.note("hello")
    stats = session_stats(tmp_path)
    assert stats["session_count"] == 2
    assert stats["action_count"] == 4
    assert stats["kinds"] == {"cli": 2, "gui": 1, "note": 1}
    assert stats["cli_total"] == 2
    assert stats["cli_failed"] == 1
    assert stats["cli_success_rate"] == 0.5
    assert stats["first_started"] and stats["last_ended"]


def test_export_html(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="html-sess", agent="web") as rec:
        rec.run("echo <b>hi</b>")
        rec.log_file("f.txt", "write", before="a\n", after="b\n")
        rec.log_gui("click", target="#x")
    session = load_session(rec.session_path)
    out = export_html(session, tmp_path / "report.html")
    content = out.read_text(encoding="utf-8")
    assert "Agent Action Audit Trail: html-sess" in content
    assert "&lt;b&gt;hi&lt;/b&gt;" in content
    assert "<table>" in content
    assert "diff" in content


def test_cli_stats(tmp_path, capsys):
    main(["run", "echo stat-me", "--dir", str(tmp_path), "--name", "st"])
    capsys.readouterr()
    assert main(["stats", "--dir", str(tmp_path)]) == 0
    out = capsys.readouterr().out
    assert "Sessions: 1" in out
    assert "CLI:" in out
    assert "100.0%" in out


def test_cli_export_html(tmp_path, capsys):
    main(["run", "echo html-cli", "--dir", str(tmp_path), "--name", "hx"])
    capsys.readouterr()
    out_file = tmp_path / "out.html"
    assert main(["export", "hx", "--dir", str(tmp_path), "--format", "html", "-o", str(out_file)]) == 0
    assert "<html" in out_file.read_text(encoding="utf-8")


def test_cli_export_bad_format(tmp_path, capsys):
    main(["run", "echo x", "--dir", str(tmp_path), "--name", "bf"])
    capsys.readouterr()
    import argparse
    from agent_action_recorder.cli import build_parser
    parser = build_parser()
    args = parser.parse_args(["export", "bf", "--dir", str(tmp_path), "--format", "markdown", "-o", str(tmp_path / "o.md")])
    args.format = "pdf"
    from agent_action_recorder.cli import cmd_export
    assert cmd_export(args) == 2
