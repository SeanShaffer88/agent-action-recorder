from __future__ import annotations

import time
from pathlib import Path

from .recorder import ActionRecorder

IGNORED_DIRS = {".git", "__pycache__", ".pytest_cache", ".venv", "node_modules", ".mypy_cache", ".ruff_cache"}


class FileWatcher:
    def __init__(self, recorder: ActionRecorder, root: Path, interval: float = 0.5) -> None:
        self.recorder = recorder
        self.root = Path(root).expanduser().resolve()
        self.interval = interval
        self._snapshot: dict[str, tuple[float, int]] | None = None

    def _scan(self) -> dict[str, tuple[float, int]]:
        current: dict[str, tuple[float, int]] = {}
        if not self.root.is_dir():
            return current
        for path in self.root.rglob("*"):
            if not path.is_file():
                continue
            rel = str(path.relative_to(self.root))
            if any(part in IGNORED_DIRS for part in path.parts):
                continue
            try:
                stat = path.stat()
            except OSError:
                continue
            current[rel] = (stat.st_mtime, stat.st_size)
        return current

    def snapshot(self) -> dict[str, tuple[float, int]]:
        self._snapshot = self._scan()
        return self._snapshot

    def poll_once(self) -> list[tuple[str, str]]:
        current = self._scan()
        previous = self._snapshot if self._snapshot is not None else self.snapshot()
        changes: list[tuple[str, str]] = []
        prev_keys: set[str] = set(previous)
        curr_keys: set[str] = set(current)
        for rel in sorted(curr_keys - prev_keys):
            changes.append((rel, "create"))
        for rel in sorted(prev_keys - curr_keys):
            changes.append((rel, "delete"))
        for rel in sorted(curr_keys & prev_keys):
            if current[rel] != previous[rel]:
                changes.append((rel, "write"))
        self._snapshot = current
        return changes

    def record_changes(self) -> list[tuple[str, str]]:
        recorded = []
        for rel, operation in self.poll_once():
            self.recorder.log_file(str(self.root / rel), operation)
            recorded.append((rel, operation))
        return recorded

    def run_forever(self, on_change=None) -> None:
        self.snapshot()
        while True:
            changes = self.record_changes()
            if changes and on_change is not None:
                on_change(changes)
            time.sleep(self.interval)
