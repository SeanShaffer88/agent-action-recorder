# AgentTrail (Rust)

Standalone, **offline-capable, zero-telemetry** Windows desktop + CLI utility that records file edits, CLI/shell commands, process launches, and GUI interactions executed by AI coding agents and desktop assistants (Claude, ChatGPT desktop control, Codex, local LLM agents) — producing a **replayable, step-by-step audit trail** for debugging autonomous workflows and safely rolling back unwanted changes.

Runs 100% locally. No accounts, no network calls, no ads. Minimal dependencies (`serde`/`serde_json` only; `windows-sys` on Windows targets). Broad Windows 10/11 compatibility.

> Lives alongside the Python `agent-action-recorder` package in this repo — same concept, native Windows tool.

## Build

```bash
cargo build --release          # CLI + (on Windows) GUI in target/release/agent-trail.exe
cargo test                     # unit + integration tests (diff/rollback integrity, ordering, serialization)
```

## Layout

```
src/
  cli/        hand-rolled CLI, full subcommand parity with the GUI
  capture/    events.rs (ActionEvent model), recorder.rs (JSONL sessions),
              watcher.rs (ReadDirectoryChangesW on Windows, polling fallback),
              process.rs (command runner: exit codes, stdout/stderr, duration),
              gui_input.rs (Win32 low-level hooks + sensitive-field redaction)
  snapshot/   diff.rs (unified diff + apply), store.rs (checkpoints, hashes, rollback)
  timeline/   chronological store: ordering, search/filter, group-by-session
  export/     json.rs, markdown.rs, html.rs, table.rs
  ui/         Win32 dark/Gruvbox timeline GUI (cfg(windows)); stub elsewhere
```

## CLI

```bash
agent-trail record --name fix-bug --workspace C:\repo --agent claude -- npm test   # wrap an agent run
agent-trail run "cargo build" --name build                                          # record one command
agent-trail watch --workspace C:\repo                                              # record file edits only
agent-trail list [--agent A] [--kind file|command|gui]                             # sessions table
agent-trail show <session> [--json]                                                 # one session
agent-trail timeline [--kind command] [--query "npm"]                               # merged stream
agent-trail replay <session> [--from 3 --to 9]                                      # step-by-step dry-run replay
agent-trail checkpoint <session> --label before-edit --id snap1                    # workspace checkpoint
agent-trail rollback <session> --to snap1 [--yes]                                   # restore files (dry-run default)
agent-trail export <session> --format json|markdown|html -o audit.md               # AI-ready post-mortem
agent-trail verify <session>                                                        # seq-order integrity check
agent-trail gui                                                                     # desktop UI (Windows)
```

Sessions are JSONL files in `%USERPROFILE%\.agenttrail\sessions\` (override with `AGENTTRAIL_SESSION_DIR`); snapshots in `%USERPROFILE%\.agenttrail\snapshots\` (`AGENTTRAIL_SNAPSHOT_DIR`).

## Capture details

- **Files:** on Windows, native `ReadDirectoryChangesW` (create/modify/delete/rename) with pre-edit snapshots producing exact unified diffs per change. A polling watcher is used on non-Windows dev builds.
- **Commands/processes:** child processes launched during a session are recorded with command line, cwd, exit code, duration, and truncated stdout/stderr.
- **GUI input (optional, `--gui-input`):** active-window focus, clicks, and keystroke metadata via Win32 low-level hooks; password/secret fields and known token formats are redacted automatically.

## Safety

Replay is always a dry-run rendering; rollback is a dry-run unless `--yes`. Secrets (API keys, tokens, private key blocks, sensitive env vars) are redacted before anything is written.

## Desktop GUI (Windows)

`agent-trail gui` opens the Win32 timeline UI: dark charcoal/Gruvbox palette, a clickable session drawer on the left, a chronological timeline with kind-colored rows, a detail pane showing diffs and command output for the selected event, and **New checkpoint** / **Rollback…** buttons (rollback asks for confirmation and restores the selected session's workspace to its latest recorded checkpoint). CLI parity: every GUI action maps to a CLI subcommand.

## Release packaging (Windows)

Automated by `.github/workflows/release.yml` on every `v*` tag (windows-latest runner):

- `AgentTrail-Portable.zip` — the single `agent-trail.exe` release binary + README; runs from any folder, data in `%USERPROFILE%\.agenttrail`
- `AgentTrail-Setup.msi` — WiX v3 installer (`agent-trail/installer.wxs`) installing to `Program Files\AgentTrail`
- `AgentTrail-Setup.exe` — WiX Burn bootstrapper (`agent-trail/bundle.wxs`) wrapping the MSI

Manual equivalent: `cargo build --release`, `candle installer.wxs -arch x64 && light installer.wixobj -ext WixUIExtension -out AgentTrail-Setup.msi`, `Compress-Archive` for the portable zip.

## License

MIT
