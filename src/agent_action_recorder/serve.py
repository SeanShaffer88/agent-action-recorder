from __future__ import annotations

import html
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any
from urllib.parse import unquote, urlparse

from .storage import list_sessions, load_session

HOST = "127.0.0.1"

_PAGE = """<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>agent-action-recorder</title>
<style>
body {{ font-family: -apple-system, Segoe UI, sans-serif; margin: 2rem auto; max-width: 960px; color: #1a1a1a; }}
a {{ color: #0969da; text-decoration: none; }}
table {{ border-collapse: collapse; width: 100%; }}
th, td {{ border: 1px solid #ddd; padding: 6px 10px; text-align: left; font-size: 0.9rem; }}
th {{ background: #f4f4f4; }}
pre {{ background: #f6f8fa; padding: 0.75rem; border-radius: 6px; overflow-x: auto; font-size: 0.85rem; }}
pre.diff {{ background: #fff8f0; }}
.badge {{ display: inline-block; padding: 1px 8px; border-radius: 10px; background: #eef; font-size: 0.75rem; margin-right: 4px; }}
.meta {{ color: #666; font-size: 0.85rem; }}
</style>
</head>
<body>
{body}
</body>
</html>
"""


def _e(value: Any) -> str:
    return html.escape(str(value))


def _index_body(sessions: list) -> str:
    rows = []
    for s in sessions:
        sid = _e(s["session_id"])
        kinds = " ".join(f"<span class='badge'>{_e(k)}×{c}</span>" for k, c in sorted(s["kinds"].items()))
        rows.append(
            "<tr>"
            f"<td><a href='/session/{sid}'><code>{sid[:8]}</code></a></td>"
            f"<td>{_e(s['started_at'])}</td><td>{_e(s['agent'])}</td>"
            f"<td>{s['action_count']}</td><td>{_e(s['name'])}</td><td>{kinds}</td>"
            "</tr>"
        )
    if not rows:
        rows.append("<tr><td colspan='6'>No sessions recorded yet.</td></tr>")
    return (
        "<h1>Agent Action Recorder</h1>"
        "<p class='meta'>Local-only dashboard (127.0.0.1). Sessions are stored as JSONL.</p>"
        "<table><tr><th>Session</th><th>Started</th><th>Agent</th><th>Actions</th><th>Name</th><th>Kinds</th></tr>"
        + "".join(rows)
        + "</table>"
    )


def _session_body(session: dict[str, Any]) -> str:
    meta = session.get("meta", {})
    actions = session.get("actions", [])
    parts = [
        "<p><a href='/'>&larr; all sessions</a></p>",
        f"<h1>{_e(meta.get('name', 'session'))}</h1>",
        (
            f"<p class='meta'>id <code>{_e(meta.get('session_id', ''))}</code> &middot; agent {_e(meta.get('agent', 'unknown'))}"
            f" &middot; started {_e(meta.get('started_at', ''))} &middot; ended {_e(meta.get('ended_at', ''))}"
            f" &middot; {len(actions)} actions</p>"
        ),
    ]
    for a in actions:
        det = a.details
        parts.append(f"<h3>[{a.seq}] <span class='badge'>{_e(a.kind)}</span> {_e(a.summary)}</h3>")
        parts.append(f"<p class='meta'>{_e(a.timestamp)} &middot; <code>{_e(a.action_id)}</code></p>")
        if a.kind == "cli":
            parts.append(f"<p>exit_code: {det.get('exit_code')} &middot; duration_ms: {det.get('duration_ms')}</p>")
            if det.get("stdout"):
                parts.append(f"<pre>{_e(det['stdout'])}</pre>")
            if det.get("stderr"):
                parts.append(f"<pre>{_e(det['stderr'])}</pre>")
        elif a.kind == "file" and det.get("diff"):
            parts.append(f"<pre class='diff'>{_e(det['diff'])}</pre>")
        elif a.kind == "gui":
            bits = [f"{k}: {_e(det[k])}" for k in ("target", "text", "coords", "screenshot") if det.get(k) is not None]
            if bits:
                parts.append("<p>" + " &middot; ".join(bits) + "</p>")
    return "".join(parts)


def make_handler(session_dir: Path | None):
    class AuditHandler(BaseHTTPRequestHandler):
        def log_message(self, format, *args):  # noqa: A002 - stdlib signature
            return

        def _send_html(self, body: str, status: int = 200) -> None:
            payload = _PAGE.format(body=body).encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def do_GET(self) -> None:
            path = unquote(urlparse(self.path).path)
            if path in ("/", "/index.html"):
                self._send_html(_index_body(list_sessions(session_dir)))
                return
            if path.startswith("/session/"):
                sid = path[len("/session/"):]
                for s in list_sessions(session_dir):
                    if s["session_id"].startswith(sid):
                        self._send_html(_session_body(load_session(s["path"])))
                        return
                self._send_html("<h1>404</h1><p>session not found</p>", status=404)
                return
            self._send_html("<h1>404</h1>", status=404)

    return AuditHandler


def make_server(session_dir: Path | None = None, host: str = HOST, port: int = 8765) -> ThreadingHTTPServer:
    return ThreadingHTTPServer((host, port), make_handler(session_dir))


def serve(session_dir: Path | None = None, host: str = HOST, port: int = 8765) -> tuple[str, ThreadingHTTPServer]:
    server = make_server(session_dir, host=host, port=port)
    actual_host, actual_port = server.server_address[:2]
    return f"http://{actual_host}:{actual_port}/", server
