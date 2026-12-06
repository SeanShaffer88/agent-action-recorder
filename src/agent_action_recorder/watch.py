from __future__ import annotations

import hashlib
import time
from pathlib import Path

from .recorder import ActionRecorder

IGNORED_DIRS = {".git", "__pycache__", ".pytest_cache", ".venv", "node_modules", ".mypy_cache", ".ruff_cache"}

HASH_MAX_BYTES = 1_000_000

Fingerprint = tuple


class FileWatcher:
    def __init__(self, recorder: ActionRecorder, root: Path, interval: float = 0.5) -> None:
        self.recorder = recorder
        self.root = Path(root).expanduser().resolve()
        self.interval = interval
        self._snapshot: dict[str, Fingerprint] | None = None

    def _fingerprint(self, path: Path) -> Fingerprint:
        stat = path.stat()
        if stat.st_size <= HASH_MAX_BYTES:
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            return ("hash", digest)
        return ("stat", stat.st_mtime, stat.st_size)

    def _scan(self) -> dict[str, Fingerprint]:
        current: dict[str, Fingerprint] = {}
        if not self.root.is_dir():
            return current
        for path in self.root.rglob("*"):
            if not path.is_file():
                continue
            rel = str(path.relative_to(self.root))
            if any(part in IGNORED_DIRS for part in path.parts):
                continue
            try:
                current[rel] = self._fingerprint(path)
            except OSError:
                continue
        return current

    def snapshot(self) -> dict[str, Fingerprint]:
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
