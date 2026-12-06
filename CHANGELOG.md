# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
