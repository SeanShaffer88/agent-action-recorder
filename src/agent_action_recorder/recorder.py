from __future__ import annotations

import difflib
import json
import subprocess
import threading
import time
import uuid
from datetime import datetime, timezone
from pathlib import Path
from re import Pattern
from typing import Any

from .integrity import GENESIS, compute_integrity
from .models import FILE_OPERATIONS, GUI_EVENTS, Action, session_header, utc_now_iso
from .redact import redact_text
from .replay import DangerousCommandError, is_dangerous
from .storage import default_session_dir, session_path_for

MAX_CONTENT_CHARS = 20000


class ActionRecorder:
    def __init__(
        self,
        session_dir: Path | None = None,
        session_name: str | None = None,
        agent: str = "unknown-agent",
        redact: bool = True,
        extra_redact_patterns: list[tuple[Pattern[str], str]] | None = None,
        metadata: dict[str, Any] | None = None,
    ) -> None:
        self.session_dir = Path(session_dir) if session_dir else default_session_dir()
        self.session_id = uuid.uuid4().hex[:12]
        stamp = datetime.now(timezone.utc).strftime("%Y%m%d_%H%M%S_%f")[:-3]
        self.session_name = session_name or f"session-{stamp}"
        self.agent = agent
        self.redact_enabled = redact
        self.extra_redact_patterns = extra_redact_patterns or []
        self.metadata = metadata or {}
        self.session_path: Path | None = None
        self._seq = 0
        self._started_at: str = ""
        self._chain: str = GENESIS
        self._lock = threading.Lock()
        self._fh = None

    def _write_record(self, payload: dict[str, Any]) -> None:
        integrity = compute_integrity(self._chain, payload)
        payload["integrity"] = integrity
        self._fh.write(json.dumps(payload, ensure_ascii=False, default=str) + "\n")
        self._fh.flush()
        self._chain = integrity

    def start(self) -> Path:
        self.session_dir.mkdir(parents=True, exist_ok=True)
        stamp = datetime.now(timezone.utc).strftime("%Y%m%d_%H%M%S_%f")[:-3]
        self.session_path = session_path_for(self.session_dir, self.session_name, self.session_id, stamp)
        self._fh = open(self.session_path, "a", encoding="utf-8")  # noqa: SIM115 - session file stays open for the session lifetime
        self._started_at = utc_now_iso()
        self._chain = GENESIS
        header = session_header(self.session_id, self.session_name, self.agent, self.metadata)
        self._write_record(header)
        return self.session_path

    def __enter__(self) -> ActionRecorder:  # noqa: PYI034 - typing.Self requires Python 3.11+
        self.start()
        return self

    def __exit__(self, exc_type, exc, tb) -> None:
        self.close()

    def close(self) -> None:
        with self._lock:
            if self._fh is not None:
                ended_at = utc_now_iso()
                end_marker = {
                    "type": "session_end",
                    "session_id": self.session_id,
                    "ended_at": ended_at,
                    "action_count": self._seq,
                }
                self._write_record(end_marker)
                self._fh.close()
                self._fh = None

    def _emit(self, action: Action) -> Action:
        if self._fh is None:
            self.start()
        with self._lock:
            self._seq += 1
            action.seq = self._seq
            self._write_record(action.to_dict())
        return action

    def _clean(self, text: str | None) -> str | None:
        if not self.redact_enabled:
            return text
        return redact_text(text, self.extra_redact_patterns)

    def note(self, message: str, **details: Any) -> Action:
        message = self._clean(message) or ""
        if self.redact_enabled and details:
            details = {k: self._clean(v) if isinstance(v, str) else v for k, v in details.items()}
        return self._emit(Action(kind="note", summary=message, details=details))

    def log_gui(
        self,
        event: str,
        target: str | None = None,
        text: str | None = None,
        coords: tuple[int, int] | None = None,
        screenshot: str | None = None,
        **details: Any,
    ) -> Action:
        if event not in GUI_EVENTS:
            raise ValueError(f"unknown gui event: {event!r} (expected one of {GUI_EVENTS})")
        det: dict[str, Any] = dict(details)
        if target is not None:
            det["target"] = target
        if text is not None:
            det["text"] = self._clean(text)
        if coords is not None:
            det["coords"] = [int(coords[0]), int(coords[1])]
        if screenshot is not None:
            det["screenshot"] = screenshot
        summary = f"gui.{event}"
        if target:
            summary += f" on {target}"
        return self._emit(Action(kind="gui", summary=summary, details=det))

    def log_file(
        self,
        path: str,
        operation: str,
        before: str | None = None,
        after: str | None = None,
        capture: bool = False,
        max_content: int = MAX_CONTENT_CHARS,
        **details: Any,
    ) -> Action:
        if operation not in FILE_OPERATIONS:
            raise ValueError(f"unknown file operation: {operation!r} (expected one of {FILE_OPERATIONS})")
        det: dict[str, Any] = {"path": str(path), "operation": operation}
        det.update(details)
        p = Path(path).expanduser()
        if capture:
            if operation in ("create", "write") and p.is_file():
                after = p.read_text(encoding="utf-8", errors="replace")[:max_content]
            elif operation == "delete" and p.is_file():
                before = p.read_text(encoding="utf-8", errors="replace")[:max_content]
        if before is not None and len(before) > max_content:
            before = before[:max_content]
        if after is not None and len(after) > max_content:
            after = after[:max_content]
        if before is not None:
            det["before"] = before
        if after is not None:
            det["after"] = after
        if before is not None and after is not None:
            det["diff"] = "".join(
                difflib.unified_diff(
                    before.splitlines(keepends=True),
                    after.splitlines(keepends=True),
                    fromfile=f"a/{path}",
                    tofile=f"b/{path}",
                )
            )
        summary = f"file.{operation} {path}"
        return self._emit(Action(kind="file", summary=summary, details=det))

    def log_cli(
        self,
        command: str,
        cwd: str | None = None,
        exit_code: int | None = None,
        stdout: str = "",
        stderr: str = "",
        duration_ms: float | None = None,
        **details: Any,
    ) -> Action:
        det: dict[str, Any] = {
            "command": self._clean(command),
            "cwd": cwd,
            "exit_code": exit_code,
            "stdout": self._clean(stdout),
            "stderr": self._clean(stderr),
            "duration_ms": duration_ms,
        }
        det.update(details)
        return self._emit(Action(kind="cli", summary=f"$ {command}", details=det))

    def run(
        self,
        command: str,
        cwd: str | None = None,
        shell: bool = True,
        timeout: float | None = None,
        env: dict[str, str] | None = None,
        allow_dangerous: bool = False,
    ) -> dict[str, Any]:
        if is_dangerous(command) and not allow_dangerous:
            self.log_cli(command, cwd=cwd, exit_code=None, stdout="", stderr="blocked: dangerous command", blocked=True)
            raise DangerousCommandError(f"refusing to execute dangerous command: {command!r} (use allow_dangerous=True to override)")
        started = time.perf_counter()
        timed_out = False
        try:
            proc = subprocess.run(
                command,
                cwd=cwd,
                shell=shell,
                env=env,
                capture_output=True,
                text=True,
                timeout=timeout,
                check=False,
            )
            exit_code = proc.returncode
            stdout = proc.stdout or ""
            stderr = proc.stderr or ""
        except subprocess.TimeoutExpired as exc:
            timed_out = True
            exit_code = None
            stdout = (exc.stdout or b"").decode("utf-8", "replace") if isinstance(exc.stdout, bytes) else (exc.stdout or "")
            stderr = (exc.stderr or b"").decode("utf-8", "replace") if isinstance(exc.stderr, bytes) else (exc.stderr or "")
            stderr += f"\n[timed out after {timeout}s]"
        duration_ms = round((time.perf_counter() - started) * 1000, 3)
        result = {
            "command": command,
            "cwd": cwd or str(Path.cwd()),
            "exit_code": exit_code,
            "stdout": stdout,
            "stderr": stderr,
            "duration_ms": duration_ms,
            "timed_out": timed_out,
        }
        self.log_cli(**result)
        return result

    @property
    def actions_recorded(self) -> int:
        return self._seq

    @property
    def started_at(self) -> str:
        return self._started_at or utc_now_iso()
