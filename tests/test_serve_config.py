import http.client
import json
import threading

import pytest

from agent_action_recorder import ActionRecorder, load_config, serve
from agent_action_recorder.config import resolve_session_dir
from agent_action_recorder.storage import list_sessions


@pytest.fixture
def dashboard(tmp_path):
    with ActionRecorder(session_dir=tmp_path, session_name="web-sess", agent="web-agent") as rec:
        rec.run("echo web-test")
        rec.log_gui("click", target="#btn")
    url, server = serve(tmp_path, port=0)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    yield url, rec.session_path
    server.shutdown()
    server.server_close()
    thread.join(timeout=5)


def _get(url, path):
    from urllib.parse import urlparse

    parsed = urlparse(url)
    conn = http.client.HTTPConnection(parsed.hostname, parsed.port, timeout=5)
    conn.request("GET", path)
    resp = conn.getresponse()
    body = resp.read().decode("utf-8")
    conn.close()
    return resp.status, body


def test_serve_index_lists_sessions(dashboard):
    url, _ = dashboard
    status, body = _get(url, "/")
    assert status == 200
    assert "web-sess" in body
    assert "web-agent" in body
    assert "cli" in body


def test_serve_session_detail(dashboard):
    url, session_path = dashboard
    sid = list_sessions(session_path.parent)[0]["session_id"]
    status, body = _get(url, f"/session/{sid[:8]}")
    assert status == 200
    assert "web-sess" in body
    assert "echo web-test" in body
    assert "#btn" in body


def test_serve_404(dashboard):
    url, _ = dashboard
    status, _ = _get(url, "/session/zzzzzzzzzzzz")
    assert status == 404
    status, _ = _get(url, "/nope")
    assert status == 404


def test_serve_binds_loopback_only(tmp_path):
    from agent_action_recorder.serve import HOST, make_server

    assert HOST == "127.0.0.1"
    server = make_server(tmp_path, host=HOST, port=0)
    host, _ = server.server_address[:2]
    assert host == "127.0.0.1"
    server.server_close()


def test_load_config_defaults(tmp_path, monkeypatch):
    monkeypatch.setenv("AAR_CONFIG", str(tmp_path / "missing.json"))
    cfg = load_config()
    assert cfg["redact"] is True
    assert cfg["session_dir"] is None


def test_load_config_file(tmp_path, monkeypatch):
    cfg_file = tmp_path / "config.json"
    cfg_file.write_text(json.dumps({"session_dir": str(tmp_path / "sessions"), "redact": False, "unknown_key": 1}), encoding="utf-8")
    monkeypatch.setenv("AAR_CONFIG", str(cfg_file))
    cfg = load_config()
    assert cfg["session_dir"] == str(tmp_path / "sessions")
    assert cfg["redact"] is False
    assert "unknown_key" not in cfg


def test_resolve_session_dir_priority(tmp_path, monkeypatch):
    monkeypatch.setenv("AAR_CONFIG", str(tmp_path / "nope.json"))
    monkeypatch.delenv("AAR_SESSION_DIR", raising=False)
    cli_dir = resolve_session_dir(tmp_path / "cli")
    assert cli_dir == tmp_path / "cli"
    cfg = {"session_dir": str(tmp_path / "from-config"), "redact": True, "agent": "x"}
    assert resolve_session_dir(None, cfg) == tmp_path / "from-config"


def test_cli_uses_config_session_dir(tmp_path, monkeypatch, capsys):
    sessions = tmp_path / "cfg-sessions"
    cfg_file = tmp_path / "config.json"
    cfg_file.write_text(json.dumps({"session_dir": str(sessions)}), encoding="utf-8")
    monkeypatch.setenv("AAR_CONFIG", str(cfg_file))
    monkeypatch.delenv("AAR_SESSION_DIR", raising=False)
    from agent_action_recorder.cli import main

    assert main(["run", "echo cfg-dir", "--name", "cfgtest"]) == 0
    capsys.readouterr()
    assert len(list_sessions(sessions)) == 1
    assert list_sessions(sessions)[0]["name"] == "cfgtest"
