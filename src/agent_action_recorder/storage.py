from __future__ import annotations

import json
import os
import re
from datetime import datetime, timedelta, timezone
from pathlib import Path
from typing import Any, Dict, Iterator, List, Optional, Tuple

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


def iter_session_lines(path: Path) -> Iterator[Dict[str, Any]]:
    with open(path, "r", encoding="utf-8") as fh:
        for line in fh:
            line = line.strip()
            if line:
                yield json.loads(line)


def load_session(path: Path) -> Dict[str, Any]:
    meta: Dict[str, Any] = {}
    end: Dict[str, Any] = {}
    actions: List[Action] = []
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
    session_dir: Optional[Path] = None,
    agent: Optional[str] = None,
    kind: Optional[str] = None,
) -> List[Dict[str, Any]]:
    directory = Path(session_dir) if session_dir else default_session_dir()
    sessions: List[Dict[str, Any]] = []
    if not directory.is_dir():
        return sessions
    for entry in sorted(directory.glob("*.jsonl"), reverse=True):
        try:
            loaded = load_session(entry)
        except (OSError, ValueError, json.JSONDecodeError):
            continue
        meta = loaded["meta"]
        actions = loaded["actions"]
        kinds: Dict[str, int] = {}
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


def delete_session(ref: str, session_dir: Optional[Path] = None) -> Path:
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


def prune_sessions(session_dir: Optional[Path] = None, days: float = 30.0, dry_run: bool = False) -> Dict[str, List[str]]:
    directory = Path(session_dir) if session_dir else default_session_dir()
    cutoff = datetime.now(timezone.utc) - timedelta(days=days)
    pruned: List[str] = []
    kept: List[str] = []
    if directory.is_dir():
        for entry in sorted(directory.glob("*.jsonl")):
            if _session_started(entry) < cutoff:
                if not dry_run:
                    entry.unlink()
                pruned.append(entry.name)
            else:
                kept.append(entry.name)
    return {"pruned": pruned, "kept": kept, "cutoff": cutoff.isoformat(timespec="seconds")}


def session_stats(session_dir: Optional[Path] = None) -> Dict[str, Any]:
    sessions = list_sessions(session_dir)
    kinds: Dict[str, int] = {}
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


def resolve_session(ref: str, session_dir: Optional[Path] = None) -> Path:
    candidate = Path(ref).expanduser()
    if candidate.is_file():
        return candidate
    directory = Path(session_dir) if session_dir else default_session_dir()
    matches: List[Path] = []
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
