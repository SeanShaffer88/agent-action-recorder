# AgentTrail (Rust)

Standalone, **offline-capable, zero-telemetry** Windows desktop + CLI utility that records file edits, CLI/shell commands, process launches, and GUI interactions executed by AI coding agents and desktop assistants (Claude, ChatGPT desktop control, Codex, local LLM agents) — producing a **replayable, step-by-step audit trail** for debugging autonomous workflows and safely rolling back unwanted changes.

Runs locally. No accounts, network calls, or ads. Minimal dependencies (`serde`/`serde_json`; `windows-sys` on Windows). Supported releases target **Windows 11 x64**; no ARM64 builds. Linux is a development/test target.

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
               watcher.rs (CLI workspace scans; native watcher adapter),
              process.rs (command runner: exit codes, stdout/stderr, duration),
               gui_input.rs (Win32 hooks; event types only, no key values/titles)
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
agent-trail verify <session>                                                        # strict session structure check
agent-trail gui                                                                     # desktop UI (Windows)
```

Sessions are JSONL files in `%USERPROFILE%\.agenttrail\sessions\` (override with `AGENTTRAIL_SESSION_DIR`); snapshots in `%USERPROFILE%\.agenttrail\snapshots\` (`AGENTTRAIL_SNAPSHOT_DIR`).

## Capture details

- **Files:** current CLI commands compare workspace snapshots every 500 ms on all platforms. A native `ReadDirectoryChangesW` adapter exists but is not wired into the CLI. Transient edits between scans can be missed. Rename pairing and per-edit history are not guaranteed.
- **Commands/processes:** explicitly wrapped shell commands are recorded with command line, cwd, exit code, duration, and bounded stdout/stderr. Both pipes drain concurrently. Descendants are terminated when the wrapped command exits or times out; arbitrary unrelated process launches are not monitored.
- **GUI input (optional, `--gui-input`):** event types (focus, key, click) only. Raw key codes, window titles, coordinates, and field contents are deliberately omitted. A Win32 message loop delivers hooks/foreground events; hook startup/shutdown failures and queue loss make recording fail instead of silently succeeding.

## Safety

Replay is always dry-run; rollback requires `--yes`. Audit persistence recursively
redacts known token formats, private-key blocks, sensitive environment values,
and explicitly sensitive detail fields. This is not a guarantee of detecting
every possible personal datum or arbitrary secret. Existing logs are not rewritten.

Checkpoints and recovery copies are **exact, unredacted local workspace data**,
not audit logs. They can contain credentials. Keep storage private, use OS disk
encryption where required, and delete obsolete snapshots/recovery data yourself.
Unix session files use mode 0600 and checkpoint directories 0700; Windows uses
the destination's inherited ACL. Do not configure a shared/public destination.

Checkpoint/rollback reject links and Windows reparse points, unreadable files,
and included files larger than 2 MiB instead of silently skipping them. Existing
excluded directories (`.git`, `target`, `node_modules`, etc.) are untouched.
Run with an **idle workspace**: concurrent writers or hostile filesystem races
are not supported. Backup names are collision-free; existing checkpoints cannot
be overwritten. Rollback validates workspace identity, paths, sizes, and
checksums, stages backups, then restores before deleting extra files. A failed
apply attempts to recover original files and retains a `.recovery-*` directory
with `recovery.json` and numbered `before/` copies for manual recovery.
Empty directories created during an unsuccessful restore may remain.

`verify` rejects malformed JSON, invalid record order/identity/sequence, count
mismatches, and incomplete sessions. It does **not** authenticate session content.
Checkpoint FNV checksums detect accidental corruption, not deliberate changes
to both blobs and manifests. See [DECISIONS.md](DECISIONS.md) for trade-offs.

### Verification

`cargo test --locked` covers rollback rejection/recovery, nested log redaction,
large concurrent stdout/stderr, Unicode truncation, timeout cleanup, session
corruption, and executable CLI flows. Windows CI executes the native process
adapter. Interactive hooks still need a real Windows desktop:

```powershell
cargo test --locked hooks_install_and_shutdown -- --ignored --test-threads=1
agent-trail record --gui-input --workspace C:\test-workspace -- ping -n 10 127.0.0.1
```

During the recording, switch windows, click, and type synthetic text. Confirm
focus/key/click events appear without titles, coordinates, or key values.
After the command exits, confirm hooks stop and normal input works.
Never use real credentials during this check.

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
