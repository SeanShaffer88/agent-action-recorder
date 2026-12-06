# Changelog — AgentTrail (Rust)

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
