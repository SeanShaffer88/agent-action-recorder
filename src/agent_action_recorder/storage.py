from __future__ import annotations

import json
import os
import re
from collections.abc import Iterator
from datetime import datetime, timedelta, timezone
from pathlib import Path
from typing import Any

from .integrity import GENESIS, compute_integrity
from .models import Action

SESSION_FILE_RE = re.compile(r"^(?P<stamp>\d{8}_\d{6}(?:_\d{3})?)_(?P<name>[A-Za-z0-9._\-]+)_(?P<sid>[0-9a-f]{12})\.jsonl$")


def default_session_dir() -> Path:
    env = os.environ.get("AAR_SESSION_DIR")
    if env:
        return Path(env).expanduser()
    return Path.home() / ".agent-action-recorder" / "sessions"


def slugify(name: str) -> str:
    slug = re.sub(r"[^A-Za-z0-9._\-]+", "-", name.strip()).strip("-.")
    return slug or "session"


def session_path_for(session_dir: Path, name: str, session_id: str, started_stamp: str) -> Path:
    return Path(session_dir) / f"{started_stamp}_{slugify(name)}_{session_id}.jsonl"


def iter_session_lines(path: Path) -> Iterator[dict[str, Any]]:
    with open(path, encoding="utf-8") as fh:
        for raw_line in fh:
            line = raw_line.strip()
            if line:
                yield json.loads(line)


def load_session(path: Path) -> dict[str, Any]:
    meta: dict[str, Any] = {}
    end: dict[str, Any] = {}
    actions: list[Action] = []
    for record in iter_session_lines(path):
        rtype = record.get("type")
        if rtype == "session":
            meta = record
        elif rtype == "session_end":
            end = record
        else:
            actions.append(Action.from_dict(record))
    actions.sort(key=lambda a: a.seq)
    if end:
        meta["ended_at"] = end.get("ended_at", "")
        meta["recorded_action_count"] = end.get("action_count", len(actions))
    return {"meta": meta, "actions": actions, "path": Path(path)}


def list_sessions(
    session_dir: Path | None = None,
    agent: str | None = None,
    kind: str | None = None,
) -> list[dict[str, Any]]:
    directory = Path(session_dir) if session_dir else default_session_dir()
    sessions: list[dict[str, Any]] = []
    if not directory.is_dir():
        return sessions
    for entry in sorted(directory.glob("*.jsonl"), reverse=True):
        try:
            loaded = load_session(entry)
        except (OSError, ValueError, json.JSONDecodeError):
            continue
        meta = loaded["meta"]
        actions = loaded["actions"]
        kinds: dict[str, int] = {}
        for action in actions:
            kinds[action.kind] = kinds.get(action.kind, 0) + 1
        sessions.append(
            {
                "path": entry,
                "session_id": meta.get("session_id", ""),
                "name": meta.get("name", entry.stem),
                "agent": meta.get("agent", ""),
                "started_at": meta.get("started_at", ""),
                "ended_at": meta.get("ended_at") or (actions[-1].timestamp if actions else ""),
                "action_count": len(actions),
                "kinds": kinds,
            }
        )
    if agent is not None:
        sessions = [s for s in sessions if s["agent"] == agent]
    if kind is not None:
        sessions = [s for s in sessions if kind in s["kinds"]]
    return sessions


def delete_session(ref: str, session_dir: Path | None = None) -> Path:
    path = resolve_session(ref, session_dir)
    path.unlink()
    return path


def _session_started(entry: Path) -> datetime:
    try:
        meta = next((r for r in iter_session_lines(entry) if r.get("type") == "session"), {})
        started = meta.get("started_at", "")
        if started:
            return datetime.fromisoformat(started)
    except (OSError, ValueError, json.JSONDecodeError):
        pass
    return datetime.fromtimestamp(entry.stat().st_mtime, tz=timezone.utc)


def verify_session(path: Path) -> dict[str, Any]:
    chain = GENESIS
    records = 0
    chained = 0
    mismatches: list[dict[str, Any]] = []
    try:
        lines = [ln for ln in Path(path).read_text(encoding="utf-8").splitlines() if ln.strip()]
    except OSError as exc:
        return {"valid": False, "error": str(exc), "records": 0}
    for index, line in enumerate(lines):
        try:
            record = json.loads(line)
        except json.JSONDecodeError as exc:
            return {"valid": False, "error": f"line {index + 1}: invalid JSON: {exc}", "records": records}
        records += 1
        stored = record.get("integrity")
        if stored is None:
            continue
        chained += 1
        expected = compute_integrity(chain, record)
        if expected != stored:
            mismatches.append({"line": index + 1, "stored": stored, "expected": expected})
        chain = stored
    if not chained:
        return {"valid": True, "legacy": True, "records": records, "mismatches": []}
    return {"valid": not mismatches, "legacy": False, "records": records, "mismatches": mismatches}


def prune_sessions(session_dir: Path | None = None, days: float = 30.0, dry_run: bool = False) -> dict[str, list[str]]:
    directory = Path(session_dir) if session_dir else default_session_dir()
    cutoff = datetime.now(timezone.utc) - timedelta(days=days)
    pruned: list[str] = []
    kept: list[str] = []
    if directory.is_dir():
        for entry in sorted(directory.glob("*.jsonl")):
            if _session_started(entry) < cutoff:
                if not dry_run:
                    entry.unlink()
                pruned.append(entry.name)
            else:
                kept.append(entry.name)
    return {"pruned": pruned, "kept": kept, "cutoff": cutoff.isoformat(timespec="seconds")}


def session_stats(session_dir: Path | None = None) -> dict[str, Any]:
    sessions = list_sessions(session_dir)
    kinds: dict[str, int] = {}
    cli_total = 0
    cli_failed = 0
    started = ""
    ended = ""
    for s in sessions:
        for kind, count in s["kinds"].items():
            kinds[kind] = kinds.get(kind, 0) + count
        if s["started_at"] and (not started or s["started_at"] < started):
            started = s["started_at"]
        if s["ended_at"] and (not ended or s["ended_at"] > ended):
            ended = s["ended_at"]
    for s in sessions:
        path = s["path"]
        loaded = load_session(path)
        for action in loaded["actions"]:
            if action.kind == "cli":
                cli_total += 1
                if action.details.get("exit_code") not in (0, None):
                    cli_failed += 1
    return {
        "session_count": len(sessions),
        "action_count": sum(s["action_count"] for s in sessions),
        "kinds": kinds,
        "cli_total": cli_total,
        "cli_failed": cli_failed,
        "cli_success_rate": (round((cli_total - cli_failed) / cli_total, 4) if cli_total else None),
        "first_started": started,
        "last_ended": ended,
        "sessions": sessions,
    }


def resolve_session(ref: str, session_dir: Path | None = None) -> Path:
    candidate = Path(ref).expanduser()
    if candidate.is_file():
        return candidate
    directory = Path(session_dir) if session_dir else default_session_dir()
    matches: list[Path] = []
    if directory.is_dir():
        for entry in directory.glob("*.jsonl"):
            if ref in entry.name or ref == entry.stem:
                matches.append(entry)
            else:
                try:
                    meta = next((r for r in iter_session_lines(entry) if r.get("type") == "session"), {})
                except (OSError, ValueError, json.JSONDecodeError):
                    continue
                if meta.get("session_id", "").startswith(ref):
                    matches.append(entry)
    if not matches:
        raise FileNotFoundError(f"no session matches {ref!r} in {directory}")
    if len(matches) > 1:
        names = ", ".join(m.name for m in matches)
        raise ValueError(f"session reference {ref!r} is ambiguous: {names}")
    return matches[0]
