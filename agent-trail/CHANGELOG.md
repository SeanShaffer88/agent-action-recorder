# Changelog — AgentTrail (Rust)

## [0.1.1] - 2026-12-05

### Fixed
- Rollback: collision-free blobs, strict path/workspace/checksum preflight,
  fail-closed scanning, recovery staging, restore-before-delete, and retained
  recovery copies after failed apply. Reject ambiguous legacy snapshots.
- Audit persistence: recursive detail/metadata redaction, private Unix log
  permissions, unique create-only sessions, consistent recorder lock order.
- Process capture: concurrent bounded pipe draining, Unicode-safe truncation,
  Windows suspended-start Job Objects and restricted handle inheritance,
  Unix process-group cleanup, explicit timeout/failure reporting.
- Input hooks: real message pump, foreground callbacks, callback chaining,
  installation checks, shutdown/unhooking, bounded queues with loss reporting.
  Collect event types only; omit key values, titles, and coordinates.
- Verification: strict JSON/record identity/order/count validation and required
  completion footer; no silently discarded malformed records.
- CLI recording: bounded queues drained during execution, joined watcher and
  hook lifetimes, flushed sessions, and command options excluded from execution.

### Changed
- Supported release target: Windows 11 x64. Commit the Rust lockfile; CI tests
  Windows and Linux. MSI/Burn versions updated to 0.1.1.
- Document exact checkpoint data vs redacted logs and structural vs
  cryptographic integrity; correct the file-watching and process-capture claims.

## [0.1.0] - 2026-12-06

### Added
- Core capture engine: JSONL session recorder; unified-diff engine with apply; checkpoint snapshots (hash manifest + content copies) and safe rollback; process/command runner (exit code, cwd, stdout/stderr, duration, timeout); file watcher (`ReadDirectoryChangesW` on Windows, polling fallback); optional Win32 GUI-input hooks with sensitive-field redaction; secret redaction (API keys, tokens, private keys, sensitive env vars)
- Timeline store: chronological ordering, kind/query/session filters, group-by-session
- Exporters: JSON, Markdown post-mortem, standalone dark HTML, console table
- CLI with full parity: `record`, `run`, `watch`, `list`, `show`, `timeline`, `replay`, `checkpoint`, `rollback`, `export`, `verify`, `gui`
- Win32 desktop UI: dark Gruvbox/charcoal palette, clickable session drawer and timeline, detail pane with diffs/command output, New checkpoint / Rollback buttons with confirm dialog, status bar
- Release packaging: `.github/workflows/release.yml` on `v*` tags builds `AgentTrail-Portable.zip`, `AgentTrail-Setup.msi` (WiX v3, `installer.wxs`) and `AgentTrail-Setup.exe` (Burn bundle, `bundle.wxs`)
- CI: `windows-latest` job runs Python tests + `cargo test` + release build (compiles all `cfg(windows)` code); `cargo check --target x86_64-pc-windows-msvc --all-targets` verified locally
- 20 tests: diff/rollback integrity, event ordering, serialization, redaction, end-to-end record→watch→export→rollback
