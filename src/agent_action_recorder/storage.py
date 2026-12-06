from __future__ import annotations

import json
import os
import re
from pathlib import Path
from typing import Any, Dict, Iterator, List, Optional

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
    actions: List[Action] = []
    for record in iter_session_lines(path):
        if record.get("type") == "session":
            meta = record
        else:
            actions.append(Action.from_dict(record))
    actions.sort(key=lambda a: a.seq)
    return {"meta": meta, "actions": actions, "path": Path(path)}


def list_sessions(session_dir: Optional[Path] = None) -> List[Dict[str, Any]]:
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
                "ended_at": actions[-1].timestamp if actions else "",
                "action_count": len(actions),
                "kinds": kinds,
            }
        )
    return sessions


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
