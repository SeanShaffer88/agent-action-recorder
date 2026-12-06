from __future__ import annotations

import subprocess
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Dict, List, Optional, Sequence

from .models import Action


@dataclass
class ReplayResult:
    steps: List[Dict[str, Any]] = field(default_factory=list)
    executed: int = 0
    skipped: int = 0

    @property
    def ok(self) -> bool:
        return all(step.get("exit_code", 0) in (0, None) for step in self.steps)


def _fmt_action(action: Action) -> str:
    line = f"[{action.seq:>4}] {action.timestamp} {action.kind:<5} {action.summary}"
    det = action.details
    if action.kind == "cli":
        if det.get("exit_code") is not None:
            line += f"  (exit={det['exit_code']}, {det.get('duration_ms')}ms)"
    return line


def format_timeline(actions: Sequence[Action]) -> str:
    return "\n".join(_fmt_action(a) for a in actions)


def replay_session(
    actions: Sequence[Action],
    execute: bool = False,
    kinds: Optional[Sequence[str]] = None,
    timeout: Optional[float] = 60.0,
) -> ReplayResult:
    result = ReplayResult()
    wanted = set(kinds) if kinds else None
    for action in actions:
        if wanted and action.kind not in wanted:
            continue
        det = action.details
        if action.kind == "cli":
            step: Dict[str, Any] = {"seq": action.seq, "kind": "cli", "command": det.get("command", "")}
            if execute:
                proc = subprocess.run(
                    det.get("command", ""),
                    cwd=det.get("cwd") or None,
                    shell=True,
                    capture_output=True,
                    text=True,
                    timeout=timeout,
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
    lines: List[str] = []
    mode = "EXECUTE" if execute else "DRY-RUN"
    lines.append(f"# Replay ({mode}) — {len(result.steps)} step(s), {result.executed} executed, {result.skipped} dry-run")
    for step in result.steps:
        if step["kind"] == "cli":
            prefix = "RUN " if execute else "DRY "
            lines.append(f"\n## [{step['seq']}] {prefix}$ {step['command']}")
            if execute:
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


def export_markdown(session: Dict[str, Any], out_path: Path) -> Path:
    meta = session.get("meta", {})
    actions = session.get("actions", [])
    lines: List[str] = [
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
