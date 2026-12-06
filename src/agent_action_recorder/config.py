from __future__ import annotations

import json
import os
from pathlib import Path
from typing import Any

DEFAULT_CONFIG: dict[str, Any] = {
    "session_dir": None,
    "agent": "unknown-agent",
    "redact": True,
}


def default_config_path() -> Path:
    env = os.environ.get("AAR_CONFIG")
    if env:
        return Path(env).expanduser()
    return Path.home() / ".agent-action-recorder" / "config.json"


def load_config(path: Path | None = None) -> dict[str, Any]:
    config = dict(DEFAULT_CONFIG)
    cfg_path = Path(path) if path else default_config_path()
    if cfg_path.is_file():
        try:
            data = json.loads(cfg_path.read_text(encoding="utf-8"))
            if isinstance(data, dict):
                config.update({k: v for k, v in data.items() if k in DEFAULT_CONFIG})
        except (OSError, ValueError, json.JSONDecodeError):
            pass
    return config


def resolve_session_dir(cli_dir: Path | None = None, config: dict[str, Any] | None = None) -> Path:
    if cli_dir is not None:
        return Path(cli_dir).expanduser()
    cfg = config if config is not None else load_config()
    if cfg.get("session_dir"):
        return Path(cfg["session_dir"]).expanduser()
    from .storage import default_session_dir

    return default_session_dir()
