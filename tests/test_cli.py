import json

from agent_action_recorder.cli import main


def test_cli_run_then_list_and_show(tmp_path, capsys):
    assert main(["run", "echo cli-works", "--dir", str(tmp_path), "--name", "cli-sess"]) == 0
    captured = capsys.readouterr()
    assert "cli-works" in captured.out

    assert main(["list", "--dir", str(tmp_path)]) == 0
    out = capsys.readouterr().out
    assert "cli-sess" in out
    assert "aar-cli" in out

    assert main(["show", "cli-sess", "--dir", str(tmp_path)]) == 0
    out = capsys.readouterr().out
    assert "cli" in out and "echo cli-works" in out


def test_cli_replay_dry_run(tmp_path, capsys):
    main(["run", "echo replay-me", "--dir", str(tmp_path), "--name", "rp"])
    capsys.readouterr()
    assert main(["replay", "rp", "--dir", str(tmp_path)]) == 0
    out = capsys.readouterr().out
    assert "DRY-RUN" in out
    assert "not executed" in out


def test_cli_replay_execute(tmp_path, capsys):
    main(["run", "echo executed-ok", "--dir", str(tmp_path), "--name", "ex"])
    capsys.readouterr()
    assert main(["replay", "ex", "--dir", str(tmp_path), "--execute"]) == 0
    out = capsys.readouterr().out
    assert "EXECUTE" in out
    assert "executed-ok" in out


def test_cli_export(tmp_path, capsys):
    main(["run", "echo export-me", "--dir", str(tmp_path), "--name", "expt"])
    capsys.readouterr()
    out_file = tmp_path / "report.md"
    assert main(["export", "expt", "--dir", str(tmp_path), "-o", str(out_file)]) == 0
    content = out_file.read_text(encoding="utf-8")
    assert "export-me" in content
    assert "Audit Trail" in content


def test_cli_show_unknown_session(tmp_path, capsys):
    assert main(["show", "nope", "--dir", str(tmp_path)]) == 2
    err = capsys.readouterr().err
    assert "error" in err


def test_cli_session_file_valid_jsonl(tmp_path):
    main(["run", "echo one", "--dir", str(tmp_path), "--name", "jsonl-check"])
    files = list(tmp_path.glob("*.jsonl"))
    assert len(files) == 1
    records = [json.loads(line) for line in files[0].read_text().splitlines() if line.strip()]
    assert records[0]["type"] == "session"
    assert records[1]["kind"] == "cli"
