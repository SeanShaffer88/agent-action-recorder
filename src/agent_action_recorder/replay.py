from __future__ import annotations

import html
import json
import re
import subprocess
from collections.abc import Sequence
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from .models import Action


class DangerousCommandError(Exception):
    pass


DANGEROUS_PATTERNS: list[re.Pattern[str]] = [
    re.compile(r"\brm\s+(-[a-zA-Z]*r[a-zA-Z]*f[a-zA-Z]*|-[a-zA-Z]*f[a-zA-Z]*r[a-zA-Z]*)\s+(/|~|\$HOME)\S*", re.IGNORECASE),
    re.compile(r"\bmkfs(\.[a-z0-9]+)?\b", re.IGNORECASE),
    re.compile(r"\bdd\b[^|]*\bof=/dev/", re.IGNORECASE),
    re.compile(r">\s*/dev/sd[a-z]", re.IGNORECASE),
    re.compile(r":\(\)\s*\{\s*:\|:&\s*\}\s*;:"),
    re.compile(r"\b(shutdown|reboot|poweroff|halt)\b", re.IGNORECASE),
    re.compile(r"\bchmod\s+-R\s+777\s+/", re.IGNORECASE),
]


def is_dangerous(command: str) -> bool:
    return any(pattern.search(command) for pattern in DANGEROUS_PATTERNS)


@dataclass
class ReplayResult:
    steps: list[dict[str, Any]] = field(default_factory=list)
    executed: int = 0
    skipped: int = 0
    blocked: list[dict[str, Any]] = field(default_factory=list)

    @property
    def ok(self) -> bool:
        return all(step.get("exit_code", 0) in (0, None) for step in self.steps)


def _fmt_action(action: Action) -> str:
    line = f"[{action.seq:>4}] {action.timestamp} {action.kind:<5} {action.summary}"
    det = action.details
    if action.kind == "cli" and det.get("exit_code") is not None:
        line += f"  (exit={det['exit_code']}, {det.get('duration_ms')}ms)"
    return line


def format_timeline(actions: Sequence[Action]) -> str:
    return "\n".join(_fmt_action(a) for a in actions)


def replay_session(
    actions: Sequence[Action],
    execute: bool = False,
    kinds: Sequence[str] | None = None,
    timeout: float | None = 60.0,
    allow_dangerous: bool = False,
) -> ReplayResult:
    result = ReplayResult()
    wanted = set(kinds) if kinds else None
    for action in actions:
        if wanted and action.kind not in wanted:
            continue
        det = action.details
        if action.kind == "cli":
            step: dict[str, Any] = {"seq": action.seq, "kind": "cli", "command": det.get("command", "")}
            if execute and is_dangerous(det.get("command", "")) and not allow_dangerous:
                step["blocked"] = True
                step["exit_code"] = None
                result.blocked.append(step)
                result.steps.append(step)
                continue
            if execute:
                proc = subprocess.run(
                    det.get("command", ""),
                    cwd=det.get("cwd") or None,
                    shell=True,
                    capture_output=True,
                    text=True,
                    timeout=timeout,
                    check=False,
                )
                step["exit_code"] = proc.returncode
                step["stdout"] = proc.stdout
                step["stderr"] = proc.stderr
                result.executed += 1
            else:
                step["exit_code"] = None
                step["dry_run"] = True
                result.skipped += 1
            result.steps.append(step)
        elif action.kind == "file":
            result.steps.append(
                {
                    "seq": action.seq,
                    "kind": "file",
                    "operation": det.get("operation"),
                    "path": det.get("path"),
                    "diff": det.get("diff", ""),
                }
            )
        elif action.kind == "gui":
            result.steps.append({"seq": action.seq, "kind": "gui", "event": action.summary, "details": det})
        else:
            result.steps.append({"seq": action.seq, "kind": action.kind, "summary": action.summary})
    return result


def render_replay(result: ReplayResult, execute: bool = False) -> str:
    lines: list[str] = []
    mode = "EXECUTE" if execute else "DRY-RUN"
    lines.append(f"# Replay ({mode}) — {len(result.steps)} step(s), {result.executed} executed, {result.skipped} dry-run")
    for step in result.steps:
        if step["kind"] == "cli":
            prefix = "RUN " if execute else "DRY "
            if step.get("blocked"):
                prefix = "BLOCKED "
            lines.append(f"\n## [{step['seq']}] {prefix}$ {step['command']}")
            if step.get("blocked"):
                lines.append("(dangerous command not executed; pass --allow-dangerous to override)")
            elif execute:
                lines.append(f"exit={step.get('exit_code')}")
                if step.get("stdout"):
                    lines.append("```\n" + step["stdout"].rstrip() + "\n```")
                if step.get("stderr"):
                    lines.append("stderr:\n```\n" + step["stderr"].rstrip() + "\n```")
            else:
                lines.append("(not executed; pass --execute to run)")
        elif step["kind"] == "file":
            lines.append(f"\n## [{step['seq']}] FILE {step.get('operation')} {step.get('path')}")
            if step.get("diff"):
                lines.append("```diff\n" + step["diff"].rstrip() + "\n```")
        elif step["kind"] == "gui":
            lines.append(f"\n## [{step['seq']}] GUI {step.get('event')}")
        else:
            lines.append(f"\n## [{step['seq']}] NOTE {step.get('summary')}")
    return "\n".join(lines) + "\n"


def export_markdown(session: dict[str, Any], out_path: Path) -> Path:
    meta = session.get("meta", {})
    actions = session.get("actions", [])
    lines: list[str] = [
        f"# Agent Action Audit Trail: {meta.get('name', 'session')}",
        "",
        f"- Session ID: `{meta.get('session_id', '')}`",
        f"- Agent: {meta.get('agent', 'unknown')}",
        f"- Started: {meta.get('started_at', '')}",
        f"- Actions: {len(actions)}",
        "",
        "## Timeline",
        "",
        "| # | Timestamp | Kind | Summary |",
        "|---|-----------|------|---------|",
    ]
    for a in actions:
        lines.append(f"| {a.seq} | {a.timestamp} | {a.kind} | {a.summary} |")
    lines.append("")
    for a in actions:
        lines.append(f"### [{a.seq}] {a.kind}: {a.summary}")
        lines.append("")
        lines.append(f"- timestamp: {a.timestamp}")
        lines.append(f"- action_id: `{a.action_id}`")
        det = a.details
        if a.kind == "cli":
            lines.append(f"- exit_code: {det.get('exit_code')}")
            lines.append(f"- duration_ms: {det.get('duration_ms')}")
            if det.get("cwd"):
                lines.append(f"- cwd: `{det['cwd']}`")
            if det.get("stdout"):
                lines.append("#### stdout")
                lines.append("```")
                lines.append(det["stdout"].rstrip())
                lines.append("```")
            if det.get("stderr"):
                lines.append("#### stderr")
                lines.append("```")
                lines.append(det["stderr"].rstrip())
                lines.append("```")
        elif a.kind == "file":
            if det.get("diff"):
                lines.append("#### diff")
                lines.append("```diff")
                lines.append(det["diff"].rstrip())
                lines.append("```")
            elif det.get("after") is not None:
                lines.append("#### content")
                lines.append("```")
                lines.append(det["after"].rstrip())
                lines.append("```")
        elif a.kind == "gui":
            for key in ("target", "text", "coords", "screenshot"):
                if det.get(key) is not None:
                    lines.append(f"- {key}: {det[key]}")
        lines.append("")
    out = Path(out_path)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("\n".join(lines), encoding="utf-8")
    return out


def export_json(session: dict[str, Any], out_path: Path) -> Path:
    payload = {
        "meta": session.get("meta", {}),
        "actions": [a.to_dict() for a in session.get("actions", [])],
    }
    out = Path(out_path)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(payload, ensure_ascii=False, indent=2, default=str) + "\n", encoding="utf-8")
    return out


def export_html(session: dict[str, Any], out_path: Path) -> Path:
    meta = session.get("meta", {})
    actions = session.get("actions", [])
    e = html.escape
    rows = []
    for a in actions:
        rows.append(
            "<tr>"
            f"<td>{a.seq}</td><td>{e(a.timestamp)}</td><td>{e(a.kind)}</td><td>{e(a.summary)}</td>"
            "</tr>"
        )
    sections = []
    for a in actions:
        det = a.details
        body = [f"<p><strong>[{a.seq}] {e(a.kind)}:</strong> {e(a.summary)}</p>",
                f"<p class='meta'>timestamp: {e(a.timestamp)} &middot; action_id: <code>{e(a.action_id)}</code></p>"]
        if a.kind == "cli":
            body.append(f"<p>exit_code: {det.get('exit_code')} &middot; duration_ms: {det.get('duration_ms')}</p>")
            if det.get("stdout"):
                body.append(f"<h4>stdout</h4><pre>{e(det['stdout'])}</pre>")
            if det.get("stderr"):
                body.append(f"<h4>stderr</h4><pre>{e(det['stderr'])}</pre>")
        elif a.kind == "file" and det.get("diff"):
            body.append(f"<h4>diff</h4><pre class='diff'>{e(det['diff'])}</pre>")
        elif a.kind == "gui":
            bits = [f"{k}: {e(str(det[k]))}" for k in ("target", "text", "coords", "screenshot") if det.get(k) is not None]
            if bits:
                body.append("<p>" + " &middot; ".join(bits) + "</p>")
        sections.append("<section>" + "\n".join(body) + "</section>")
    document = f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Agent Action Audit Trail: {e(str(meta.get('name', 'session')))}</title>
<style>
body {{ font-family: -apple-system, Segoe UI, sans-serif; margin: 2rem auto; max-width: 960px; color: #1a1a1a; }}
table {{ border-collapse: collapse; width: 100%; margin-bottom: 2rem; }}
th, td {{ border: 1px solid #ddd; padding: 6px 10px; text-align: left; font-size: 0.9rem; }}
th {{ background: #f4f4f4; }}
section {{ border: 1px solid #e2e2e2; border-radius: 6px; padding: 0.5rem 1rem; margin-bottom: 1rem; }}
pre {{ background: #f6f8fa; padding: 0.75rem; border-radius: 6px; overflow-x: auto; font-size: 0.85rem; }}
pre.diff {{ background: #fff8f0; }}
.meta {{ color: #666; font-size: 0.8rem; }}
h1 {{ font-size: 1.4rem; }}
</style>
</head>
<body>
<h1>Agent Action Audit Trail: {e(str(meta.get('name', 'session')))}</h1>
<ul>
<li>Session ID: <code>{e(str(meta.get('session_id', '')))}</code></li>
<li>Agent: {e(str(meta.get('agent', 'unknown')))}</li>
<li>Started: {e(str(meta.get('started_at', '')))}</li>
<li>Ended: {e(str(meta.get('ended_at', '')))}</li>
<li>Actions: {len(actions)}</li>
</ul>
<h2>Timeline</h2>
<table>
<tr><th>#</th><th>Timestamp</th><th>Kind</th><th>Summary</th></tr>
{''.join(rows)}
</table>
<h2>Details</h2>
{''.join(sections)}
</body>
</html>
"""
    out = Path(out_path)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(document, encoding="utf-8")
    return out
