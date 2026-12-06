# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.4.1] - 2026-12-05

### Fixed
- Native AgentTrail 0.1.1 safety update: rollback recovery, recursive audit
  redaction, bounded concurrent process capture, Windows input-hook lifecycle,
  and strict session verification. See `agent-trail/CHANGELOG.md`.
- Windows 11 x64 packaging versions and locked Rust builds.
- Python package remains 1.4.0; its public API is unchanged.

## [1.4.0] - 2026-12-06

### Added
- Tamper-evident sessions: every record in a session file is hash-chained (SHA-256 over the previous record), and `aar verify <session>` checks the chain (exit 1 on tampering; legacy sessions without a chain are reported as unverifiable)
- Dangerous-command guard: `replay --execute` and `run` refuse to execute commands matching dangerous patterns (`rm -rf` on absolute/home paths, `mkfs`, `dd of=/dev/…`, fork bombs, `shutdown`/`reboot`, …); override with `--allow-dangerous`. Blocked commands are still recorded and make `replay` exit 3 / `run` exit 3

## [1.3.0] - 2026-12-06

### Added
- `aar serve [--port N]` — local-only web dashboard (binds 127.0.0.1) listing sessions and rendering timelines, CLI output, file diffs, and GUI events; `serve()` / `make_server()` in the Python API
- Config file support (`~/.agent-action-recorder/config.json` or `$AAR_CONFIG`): `session_dir`, `agent`, `redact` defaults; `--dir` > config > `$AAR_SESSION_DIR` > default resolution order
- CI lint job (`ruff check`) with pinned rule selection; `dev` extra (`pip install .[dev]`)

### Changed
- Codebase modernized to PEP 585/604 annotations; `ruff check` is clean

## [1.2.0] - 2026-12-06

### Added
- `aar watch <dir>` records file create/write/delete events in a directory tree into a live session (Ctrl-C to stop); `FileWatcher` class in the Python API (`snapshot()`, `poll_once()`, `record_changes()`)
- `aar prune --days N [--yes]` deletes sessions older than the cutoff (dry-run by default)
- `aar replay --from N --to M` replays only a sequence-number range of a session
- `examples/record_demo.py` end-to-end demo script

## [1.1.0] - 2026-12-06

### Added
- `aar diff A B` compares two sessions (per-kind counts, CLI failure counts, changed/unique actions; exit 0 when identical, 1 when different)
- `aar delete <session> --yes` removes a session file
- `aar list --agent <name>` and `--kind <kind>` filters
- `aar show --json` and `aar export --format json` for machine-readable output
- `diff_sessions` / `export_json` in the Python API
- CONTRIBUTING.md

## [1.0.0] - 2026-12-06

### Added
- `ActionRecorder` Python API recording CLI commands (`run()` executes and records; `log_cli()` records externally run commands), file edits (`log_file()` with automatic unified diffs or on-disk capture), GUI interactions (`log_gui()`), and notes (`note()`)
- Per-session JSONL audit trails with a session header and a session-end marker (end time, action count)
- Automatic secret redaction (API keys, tokens, passwords, long environment variable values) before writes
- `aar` CLI: `run`, `list`, `show`, `replay`, `export`, `stats`
- Replay engine: dry-run by default, `--execute` to re-run recorded CLI commands, `--kind` filtering
- Markdown and HTML audit-trail export
- Aggregate session statistics (`aar stats`) including CLI success rate
- GitHub Actions CI (tests on Python 3.10-3.13, sdist/wheel build + twine check); `requires-python` is `>=3.10` (3.9 is EOL and unavailable on current runners)
- 28+ pytest tests covering recording, redaction, storage, replay, export, and the CLI
