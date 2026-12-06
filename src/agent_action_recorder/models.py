from __future__ import annotations

import json
import uuid
from dataclasses import dataclass, field
from datetime import datetime, timezone
from typing import Any, Dict, Optional

KINDS = ("gui", "file", "cli", "note")

FILE_OPERATIONS = ("create", "write", "delete", "rename", "mkdir", "chmod")
GUI_EVENTS = ("click", "double_click", "type", "key", "press", "scroll", "move", "hover", "drag", "screenshot")


def utc_now_iso() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="milliseconds")


@dataclass
class Action:
    kind: str
    summary: str
    details: Dict[str, Any] = field(default_factory=dict)
    seq: int = 0
    timestamp: str = ""
    action_id: str = ""

    def __post_init__(self) -> None:
        if self.kind not in KINDS:
            raise ValueError(f"unknown action kind: {self.kind!r} (expected one of {KINDS})")
        if not self.timestamp:
            self.timestamp = utc_now_iso()
        if not self.action_id:
            self.action_id = uuid.uuid4().hex[:12]

    def to_dict(self) -> Dict[str, Any]:
        return {
            "action_id": self.action_id,
            "seq": self.seq,
            "timestamp": self.timestamp,
            "kind": self.kind,
            "summary": self.summary,
            "details": self.details,
        }

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "Action":
        return cls(
            kind=data["kind"],
            summary=data.get("summary", ""),
            details=data.get("details", {}),
            seq=int(data.get("seq", 0)),
            timestamp=data.get("timestamp", ""),
            action_id=data.get("action_id", ""),
        )

    def to_json(self) -> str:
        return json.dumps(self.to_dict(), ensure_ascii=False, default=str)


def session_header(session_id: str, name: str, agent: str, extra: Optional[Dict[str, Any]] = None) -> Dict[str, Any]:
    header: Dict[str, Any] = {
        "type": "session",
        "session_id": session_id,
        "name": name,
        "agent": agent,
        "started_at": utc_now_iso(),
    }
    if extra:
        header.update(extra)
    return header
