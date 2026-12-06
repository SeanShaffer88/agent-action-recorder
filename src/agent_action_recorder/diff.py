from __future__ import annotations

from typing import Any

from .models import Action


def _kind_counts(actions: list[Action]) -> dict[str, int]:
    counts: dict[str, int] = {}
    for a in actions:
        counts[a.kind] = counts.get(a.kind, 0) + 1
    return counts


def diff_sessions(session_a: dict[str, Any], session_b: dict[str, Any]) -> dict[str, Any]:
    actions_a = session_a.get("actions", [])
    actions_b = session_b.get("actions", [])
    meta_a = session_a.get("meta", {})
    meta_b = session_b.get("meta", {})

    only_a: list[dict[str, Any]] = []
    only_b: list[dict[str, Any]] = []
    changed: list[dict[str, Any]] = []
    common = min(len(actions_a), len(actions_b))
    for i in range(common):
        a, b = actions_a[i], actions_b[i]
        if a.kind != b.kind or a.summary != b.summary:
            changed.append({"seq": a.seq, "a": a.summary, "b": b.summary})
    for a in actions_a[common:]:
        only_a.append({"seq": a.seq, "summary": a.summary, "kind": a.kind})
    for b in actions_b[common:]:
        only_b.append({"seq": b.seq, "summary": b.summary, "kind": b.kind})

    cli_a = [a for a in actions_a if a.kind == "cli"]
    cli_b = [a for a in actions_b if a.kind == "cli"]
    failed_a = sum(1 for a in cli_a if a.details.get("exit_code") not in (0, None))
    failed_b = sum(1 for a in cli_b if a.details.get("exit_code") not in (0, None))

    return {
        "a": {
            "name": meta_a.get("name", ""), "session_id": meta_a.get("session_id", ""),
            "agent": meta_a.get("agent", ""), "kinds": _kind_counts(actions_a),
        },
        "b": {
            "name": meta_b.get("name", ""), "session_id": meta_b.get("session_id", ""),
            "agent": meta_b.get("agent", ""), "kinds": _kind_counts(actions_b),
        },
        "cli_failures": {"a": failed_a, "b": failed_b},
        "changed": changed,
        "only_in_a": only_a,
        "only_in_b": only_b,
        "identical": not changed and not only_a and not only_b,
    }


def render_diff(result: dict[str, Any]) -> str:
    lines: list[str] = []
    a, b = result["a"], result["b"]
    lines.append(f"A: {a['name']} ({a['session_id']}, agent={a['agent']}) kinds={a['kinds']}")
    lines.append(f"B: {b['name']} ({b['session_id']}, agent={b['agent']}) kinds={b['kinds']}")
    lines.append(f"CLI failures: A={result['cli_failures']['a']}  B={result['cli_failures']['b']}")
    if result["identical"]:
        lines.append("Sessions are identical.")
        return "\n".join(lines) + "\n"
    if result["changed"]:
        lines.append("\nChanged actions:")
        for c in result["changed"]:
            lines.append(f"  [{c['seq']}] A: {c['a']}  |  B: {c['b']}")
    if result["only_in_a"]:
        lines.append("\nOnly in A:")
        for x in result["only_in_a"]:
            lines.append(f"  [{x['seq']}] {x['kind']}: {x['summary']}")
    if result["only_in_b"]:
        lines.append("\nOnly in B:")
        for x in result["only_in_b"]:
            lines.append(f"  [{x['seq']}] {x['kind']}: {x['summary']}")
    return "\n".join(lines) + "\n"
