from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

from .config import resolve_session_dir
from .diff import diff_sessions, render_diff
from .recorder import ActionRecorder
from .replay import DangerousCommandError, export_html, export_json, export_markdown, format_timeline, render_replay, replay_session
from .serve import serve
from .storage import delete_session, list_sessions, load_session, prune_sessions, resolve_session, session_stats, verify_session
from .watch import FileWatcher


def _add_dir_arg(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "--dir", type=Path, default=None,
        help="session directory (default: config file, then $AAR_SESSION_DIR, then ~/.agent-action-recorder/sessions)",
    )


def cmd_list(args: argparse.Namespace) -> int:
    sessions = list_sessions(args.dir, agent=args.agent, kind=args.kind)
    if not sessions:
        print("No sessions found.")
        return 0
    print(f"{'SESSION ID':<14} {'STARTED':<26} {'AGENT':<18} {'ACTIONS':<8} NAME")
    for s in sessions:
        print(f"{s['session_id']:<14} {s['started_at']:<26} {s['agent']:<18} {s['action_count']:<8} {s['name']}")
    return 0


def cmd_show(args: argparse.Namespace) -> int:
    path = resolve_session(args.session, args.dir)
    session = load_session(path)
    if args.json:
        payload = {"meta": session["meta"], "actions": [a.to_dict() for a in session["actions"]]}
        print(json.dumps(payload, ensure_ascii=False, indent=2, default=str))
        return 0
    meta = session["meta"]
    print(f"Session: {meta.get('name')}  (id={meta.get('session_id')}, agent={meta.get('agent')})")
    print(f"File: {path}")
    print()
    print(format_timeline(session["actions"]))
    return 0


def cmd_replay(args: argparse.Namespace) -> int:
    path = resolve_session(args.session, args.dir)
    session = load_session(path)
    actions = session["actions"]
    if args.from_seq is not None or args.to_seq is not None:
        actions = [
            a for a in actions
            if (args.from_seq is None or a.seq >= args.from_seq) and (args.to_seq is None or a.seq <= args.to_seq)
        ]
    kinds = args.kind.split(",") if args.kind else None
    result = replay_session(actions, execute=args.execute, kinds=kinds, timeout=args.timeout, allow_dangerous=args.allow_dangerous)
    print(render_replay(result, execute=args.execute))
    if result.blocked:
        return 3
    return 0 if result.ok else 1


def cmd_stats(args: argparse.Namespace) -> int:
    stats = session_stats(args.dir)
    print(f"Sessions: {stats['session_count']}")
    print(f"Actions:  {stats['action_count']}  (by kind: {stats['kinds'] or 'none'})")
    if stats["cli_total"]:
        rate = stats["cli_success_rate"]
        pct = f"{rate * 100:.1f}%" if rate is not None else "n/a"
        print(f"CLI:      {stats['cli_total']} commands, {stats['cli_failed']} failed (success rate {pct})")
    if stats["first_started"]:
        print(f"Range:    {stats['first_started']} → {stats['last_ended']}")
    return 0


def cmd_export(args: argparse.Namespace) -> int:
    path = resolve_session(args.session, args.dir)
    session = load_session(path)
    if args.format == "markdown":
        out = export_markdown(session, args.output)
    elif args.format == "html":
        out = export_html(session, args.output)
    elif args.format == "json":
        out = export_json(session, args.output)
    else:
        print(f"unsupported format: {args.format}", file=sys.stderr)
        return 2
    print(f"Exported audit trail to {out}")
    return 0


def cmd_diff(args: argparse.Namespace) -> int:
    path_a = resolve_session(args.session_a, args.dir)
    path_b = resolve_session(args.session_b, args.dir)
    result = diff_sessions(load_session(path_a), load_session(path_b))
    print(render_diff(result))
    return 0 if result["identical"] else 1


def cmd_delete(args: argparse.Namespace) -> int:
    if not args.yes:
        print("refusing to delete without --yes", file=sys.stderr)
        return 2
    path = delete_session(args.session, args.dir)
    print(f"Deleted {path}")
    return 0


def cmd_watch(args: argparse.Namespace) -> int:
    root = Path(args.path).expanduser()
    with ActionRecorder(session_dir=args.dir, session_name=args.name, agent=args.agent) as rec:
        watcher = FileWatcher(rec, root, interval=args.interval)
        watcher.snapshot()
        print(f"Watching {root} (interval {args.interval}s) — recording file changes to {rec.session_path}")
        print("Press Ctrl-C to stop.")
        try:
            watcher.run_forever(on_change=lambda changes: [print(f"  {op:<7} {rel}") for rel, op in changes])
        except KeyboardInterrupt:
            print("\nStopped watching.")
    return 0


def cmd_prune(args: argparse.Namespace) -> int:
    result = prune_sessions(args.dir, days=args.days, dry_run=not args.yes)
    mode = "would prune" if not args.yes else "pruned"
    print(f"Cutoff: {result['cutoff']}")
    for name in result["pruned"]:
        print(f"  {mode}: {name}")
    print(f"{len(result['pruned'])} session(s) {mode}, {len(result['kept'])} kept.")
    if not args.yes and result["pruned"]:
        print("Re-run with --yes to actually delete.", file=sys.stderr)
    return 0


def cmd_serve(args: argparse.Namespace) -> int:
    url, server = serve(args.dir, host=args.host, port=args.port)
    print(f"Serving audit dashboard at {url} (local only) — Ctrl-C to stop.")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\nStopped server.")
    finally:
        server.server_close()
    return 0


def cmd_verify(args: argparse.Namespace) -> int:
    path = resolve_session(args.session, args.dir)
    result = verify_session(path)
    if "error" in result:
        print(f"INVALID: {result['error']}", file=sys.stderr)
        return 1
    if result.get("legacy"):
        print(f"{path.name}: {result['records']} record(s), no integrity chain (legacy session) — cannot verify")
        return 0
    if result["valid"]:
        print(f"{path.name}: OK — {result['records']} record(s), integrity chain valid")
        return 0
    print(f"{path.name}: TAMPERED — {len(result['mismatches'])} mismatch(es):", file=sys.stderr)
    for m in result["mismatches"][:10]:
        print(f"  line {m['line']}: stored={m['stored'][:16]}… expected={m['expected'][:16]}…", file=sys.stderr)
    return 1


def cmd_run(args: argparse.Namespace) -> int:
    with ActionRecorder(session_dir=args.dir, session_name=args.name, agent=args.agent) as rec:
        try:
            result = rec.run(args.command, cwd=args.cwd, timeout=args.timeout, allow_dangerous=args.allow_dangerous)
        except DangerousCommandError as exc:
            print(f"blocked: {exc}", file=sys.stderr)
            print(f"[blocked command recorded in {rec.session_path}]", file=sys.stderr)
            return 3
        if args.note:
            rec.note(args.note)
    print(result["stdout"], end="")
    print(result["stderr"], end="", file=sys.stderr)
    print(f"[recorded in {rec.session_path}]", file=sys.stderr)
    return result["exit_code"] if result["exit_code"] is not None else 1


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="aar",
        description="AI Agent Action Recorder — replayable audit trails for autonomous agent workflows.",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_list = sub.add_parser("list", help="list recorded sessions")
    p_list.add_argument("--agent", default=None, help="only sessions from this agent")
    p_list.add_argument("--kind", default=None, help="only sessions containing this action kind (cli,file,gui,note)")
    _add_dir_arg(p_list)
    p_list.set_defaults(func=cmd_list)

    p_show = sub.add_parser("show", help="show the action timeline of a session")
    p_show.add_argument("session", help="session id, id prefix, or file name")
    p_show.add_argument("--json", action="store_true", help="emit the session as JSON")
    _add_dir_arg(p_show)
    p_show.set_defaults(func=cmd_show)

    p_diff = sub.add_parser("diff", help="compare two sessions (exit 0 if identical, 1 if different)")
    p_diff.add_argument("session_a", help="first session id, id prefix, or file name")
    p_diff.add_argument("session_b", help="second session id, id prefix, or file name")
    _add_dir_arg(p_diff)
    p_diff.set_defaults(func=cmd_diff)

    p_delete = sub.add_parser("delete", help="delete a session file (requires --yes)")
    p_delete.add_argument("session", help="session id, id prefix, or file name")
    p_delete.add_argument("--yes", action="store_true", help="confirm deletion")
    _add_dir_arg(p_delete)
    p_delete.set_defaults(func=cmd_delete)

    p_replay = sub.add_parser("replay", help="replay a session (dry-run by default)")
    p_replay.add_argument("session", help="session id, id prefix, or file name")
    p_replay.add_argument("--execute", action="store_true", help="actually re-run CLI commands (default: dry-run)")
    p_replay.add_argument("--kind", default=None, help="comma-separated kinds to replay (cli,file,gui,note)")
    p_replay.add_argument("--from", dest="from_seq", type=int, default=None, help="only replay actions with seq >= N")
    p_replay.add_argument("--to", dest="to_seq", type=int, default=None, help="only replay actions with seq <= N")
    p_replay.add_argument("--timeout", type=float, default=60.0, help="per-command timeout in seconds when executing")
    p_replay.add_argument(
        "--allow-dangerous", action="store_true",
        help="allow executing commands matching dangerous patterns (default: blocked, exit 3)",
    )
    _add_dir_arg(p_replay)
    p_replay.set_defaults(func=cmd_replay)

    p_verify = sub.add_parser("verify", help="verify the integrity chain of a session file (tamper detection)")
    p_verify.add_argument("session", help="session id, id prefix, or file name")
    _add_dir_arg(p_verify)
    p_verify.set_defaults(func=cmd_verify)

    p_export = sub.add_parser("export", help="export a session audit trail to a file")
    p_export.add_argument("session", help="session id, id prefix, or file name")
    p_export.add_argument("--format", default="markdown", choices=["markdown", "html", "json"])
    p_export.add_argument("-o", "--output", type=Path, required=True, help="output file path")
    _add_dir_arg(p_export)
    p_export.set_defaults(func=cmd_export)

    p_stats = sub.add_parser("stats", help="aggregate statistics across all sessions")
    _add_dir_arg(p_stats)
    p_stats.set_defaults(func=cmd_stats)

    p_watch = sub.add_parser("watch", help="watch a directory and record file edits into a new session (Ctrl-C to stop)")
    p_watch.add_argument("path", help="directory to watch")
    p_watch.add_argument("--name", default=None, help="session name")
    p_watch.add_argument("--agent", default="aar-watch", help="agent name recorded in the session header")
    p_watch.add_argument("--interval", type=float, default=0.5, help="polling interval in seconds")
    _add_dir_arg(p_watch)
    p_watch.set_defaults(func=cmd_watch)

    p_prune = sub.add_parser("prune", help="delete sessions older than N days (dry-run unless --yes)")
    p_prune.add_argument("--days", type=float, default=30.0, help="age threshold in days")
    p_prune.add_argument("--yes", action="store_true", help="actually delete (default: dry-run)")
    _add_dir_arg(p_prune)
    p_prune.set_defaults(func=cmd_prune)

    p_serve = sub.add_parser("serve", help="serve a local-only web dashboard of recorded sessions (127.0.0.1)")
    p_serve.add_argument("--host", default="127.0.0.1", help="bind host (default: 127.0.0.1, loopback only)")
    p_serve.add_argument("--port", type=int, default=8765, help="port (default: 8765)")
    _add_dir_arg(p_serve)
    p_serve.set_defaults(func=cmd_serve)

    p_run = sub.add_parser("run", help="run a single CLI command and record it in a new session")
    p_run.add_argument("command", help="command to execute and record")
    p_run.add_argument("--name", default=None, help="session name")
    p_run.add_argument("--agent", default="aar-cli", help="agent name recorded in the session header")
    p_run.add_argument("--cwd", default=None, help="working directory for the command")
    p_run.add_argument("--timeout", type=float, default=None)
    p_run.add_argument("--note", default=None, help="extra note to attach to the session")
    p_run.add_argument(
        "--allow-dangerous", action="store_true",
        help="allow running commands matching dangerous patterns (default: blocked, exit 3)",
    )
    _add_dir_arg(p_run)
    p_run.set_defaults(func=cmd_run)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    if getattr(args, "dir", None) is None:
        args.dir = resolve_session_dir(None)
    try:
        return args.func(args)
    except FileNotFoundError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
