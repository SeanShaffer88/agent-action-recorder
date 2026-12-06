from __future__ import annotations

import os
import re
from typing import Iterable, List, Optional, Pattern, Tuple

REDACTED = "[REDACTED]"

DEFAULT_PATTERNS: List[Tuple[Pattern[str], str]] = [
    (re.compile(r"sk-[A-Za-z0-9_\-]{16,}"), REDACTED),
    (re.compile(r"sk-ant-[A-Za-z0-9_\-]{16,}"), REDACTED),
    (re.compile(r"gh[pousr]_[A-Za-z0-9]{20,}"), REDACTED),
    (re.compile(r"github_pat_[A-Za-z0-9_]{20,}"), REDACTED),
    (re.compile(r"AKIA[0-9A-Z]{16}"), REDACTED),
    (re.compile(r"xox[baprs]-[A-Za-z0-9\-]{10,}"), REDACTED),
    (re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----", re.S), REDACTED),
    (re.compile(r"(?i)bearer\s+[A-Za-z0-9._\-+/=]{8,}"), "Bearer " + REDACTED),
    (re.compile(r"(?i)(password|passwd|secret|token|api[_-]?key|access[_-]?key)(\s*[=:]\s*)(\"[^\"]*\"|'[^']*'|\S+)"), r"\1\2" + REDACTED),
]


def redact_text(
    text: Optional[str],
    extra_patterns: Optional[Iterable[Tuple[Pattern[str], str]]] = None,
    include_env: bool = True,
) -> Optional[str]:
    if text is None:
        return None
    out = text
    patterns = list(DEFAULT_PATTERNS)
    if extra_patterns:
        patterns.extend(extra_patterns)
    for pattern, repl in patterns:
        out = pattern.sub(repl, out)
    if include_env:
        for value in os.environ.values():
            if value and len(value) >= 8 and value in out:
                out = out.replace(value, REDACTED)
    return out
