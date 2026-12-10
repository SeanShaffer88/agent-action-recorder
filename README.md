# agent-action-recorder

Review what an AI assistant did with a local record of its actions. Includes AgentTrail for Windows and a Python recorder.

**On this page:** [Start here](#start-here) · [Guide](#help-and-reference) · [Changelog](CHANGELOG.md)

## Start here

Download AgentTrail for Windows, or use the Python recorder in your own workflow. Review logs before sharing them: they may include sensitive details.

[Downloads](https://github.com/SeanShaffer88/agent-action-recorder/releases)

Logs GUI interactions, file edits, and CLI commands executed by autonomous assistants, creating a replayable audit trail for debugging agent workflows.

This repo has two implementations:

- **Python package + `aar` CLI** (repo root) — cross-platform recorder library and CLI
- **[`agent-trail/`](agent-trail/)** — standalone offline Windows desktop + CLI utility in Rust (Win32/Gruvbox UI, `ReadDirectoryChangesW` file capture, checkpoints and safe rollback)

Every action is appended to a per-session JSONL file with a sequence number, UTC timestamp, and structured details. Each session file opens with a `session` header and closes with a `session_end` marker (end time, action count). Sessions can be listed, inspected, replayed (dry-run by default), exported to Markdown or HTML audit reports, and aggregated with `aar stats`. Secrets (API keys, tokens, passwords, long env-var values) are redacted automatically before anything hits disk.

## Help and reference

<details>
<summary>Usage and troubleshooting</summary>

## Install

```bash
pip install .
```

This provides the `aar` CLI and the `agent_action_recorder` Python package. Sessions are stored in `~/.agent-action-recorder/sessions/` unless overridden with `--dir` or the `AAR_SESSION_DIR` environment variable.

## Recording from an agent (Python API)

```python
from agent_action_recorder import ActionRecorder

with ActionRecorder(session_name="fix-login-bug", agent="my-agent") as rec:
    # CLI: execute and record in one call (command, cwd, exit code, stdout/stderr, duration)
    rec.run("pytest tests/test_login.py -q")

    # ...or record a command your harness already ran:
    rec.log_cli("git push origin main", cwd="/repo", exit_code=0,
                stdout="", stderr="", duration_ms=812.4)

    # File edits: pass before/after to get an automatic unified diff
    rec.log_file("src/app.py", "write", before="a = 1\n", after="a = 2\n")
    # ...or capture the current on-disk content:
    rec.log_file("src/app.py", "write", capture=True)

    # GUI interactions
    rec.log_gui("click", target="#submit-btn", coords=(412, 88))
    rec.log_gui("type", target="#search", text="login flow")

    # Free-form notes
    rec.note("switching to the auth branch")
```

## Configuration

Defaults can be set in `~/.agent-action-recorder/config.json` (override the path with `$AAR_CONFIG`):

```json
{"session_dir": "/var/log/agent-sessions", "agent": "my-agent", "redact": true}
```

Resolution order for the session directory: `--dir` flag > config `session_dir` > `$AAR_SESSION_DIR` > `~/.agent-action-recorder/sessions`.

## Web dashboard

`aar serve` starts a dashboard bound to `127.0.0.1` only (never exposed beyond loopback) that lists all sessions and shows each session's full timeline with CLI output, file diffs, and GUI events.

## Watching file edits without API instrumentation

`aar watch <dir>` polls a directory tree and records every create/write/delete as a `file` action in a live session — useful for agents whose edits you can't instrument directly. Ignored directories: `.git`, `__pycache__`, `.venv`, `node_modules`, and similar. In Python, use `FileWatcher(recorder, path)` with `poll_once()` / `record_changes()`.

## Example

See [examples/record_demo.py](examples/record_demo.py) for an end-to-end recording demo.

`<session>` accepts a session id, an id prefix, or a file name. Replay is a dry-run unless `--execute` is passed, and even then commands matching dangerous patterns (`rm -rf /…`, `mkfs`, `dd of=/dev/…`, fork bombs, `shutdown`/`reboot`) are blocked with exit code 3 unless `--allow-dangerous` is given — the same guard applies to `aar run`. Every session record is hash-chained, so `aar verify` can detect tampering with the audit trail.

## Session format

Each session is a single `.jsonl` file: a `{"type": "session", ...}` header line, one JSON object per action, and a closing `{"type": "session_end", ...}` marker:

```json
{"action_id": "9f2c1a7b3d4e", "seq": 1, "timestamp": "2026-12-06T00:28:33.793+00:00", "kind": "cli", "summary": "$ pytest -q", "details": {"command": "pytest -q", "exit_code": 0, "stdout": "...", "stderr": "", "duration_ms": 1204.1, "cwd": "/repo"}}
```

Kinds: `cli`, `file`, `gui`, `note`.

## License

MIT

</details>

<details>
<summary>Build, tests and automation</summary>

## CLI

```bash
aar run "npm test" --name ci-run --agent my-agent   # run one command, recorded into a new session
aar list                                            # list sessions (id, agent, action counts)
aar list --agent my-agent --kind cli               # filter by agent and/or action kind
aar show <session>                                 # full action timeline
aar show <session> --json                           # machine-readable session dump
aar diff <sessionA> <sessionB>                      # compare two runs (exit 0 if identical, 1 if different)
aar replay <session>                                # dry-run replay of the recorded workflow
aar replay <session> --execute                      # actually re-run recorded CLI commands
aar replay <session> --kind cli,file                # replay only some action kinds
aar export <session> -o audit.md                    # Markdown audit report with diffs and output
aar export <session> --format html -o audit.html    # standalone HTML audit report
aar export <session> --format json -o audit.json    # machine-readable export
aar stats                                           # aggregate stats: actions by kind, CLI success rate
aar delete <session> --yes                          # delete a session file
aar prune --days 30                                 # dry-run delete of sessions older than 30 days
aar prune --days 30 --yes                           # actually delete them
aar watch ./src                                      # record file edits in a directory (Ctrl-C to stop)
aar replay <session> --from 3 --to 7               # replay only actions 3-7
aar serve --port 8765                               # local-only web dashboard at http://127.0.0.1:8765
aar verify <session>                                # check the session's integrity chain (tamper detection)
```

## Development

```bash
pip install -e . pytest
pytest
```

CI (GitHub Actions) runs the test suite on Python 3.10-3.13 and builds + checks the sdist/wheel on every push and pull request. See [CHANGELOG.md](CHANGELOG.md) for release notes.

</details>
