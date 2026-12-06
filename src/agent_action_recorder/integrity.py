from __future__ import annotations

import hashlib
import json
from typing import Any

GENESIS = ""


def canonical_json(payload: dict[str, Any]) -> str:
    return json.dumps(payload, ensure_ascii=False, sort_keys=True, default=str)


def compute_integrity(prev_hash: str, payload: dict[str, Any]) -> str:
    record = {k: v for k, v in payload.items() if k != "integrity"}
    return hashlib.sha256((prev_hash + canonical_json(record)).encode("utf-8")).hexdigest()
