# Safety decisions

## 0.1.1

- **Rollback:** validate workspace identity, relative paths (including Windows
  reparse points), unique blob names, file sizes, and checksums before changes.
  Stage a recovery copy before restoring; never delete extra files until all
  restores succeed. Keep recovery data after a failed apply.
  Alternative: direct copy/delete was smaller but could destroy unbacked data.
  Workspaces must be idle during checkpoint/rollback; this is not an OS
  filesystem transaction or protection against an adversary racing path checks.
- **Limits:** unreadable, linked, non-regular, or >2 MiB files in included
  directories reject checkpoint/rollback instead of silently disappearing.
  Existing excluded directories remain excluded. This trades permissiveness
  for an explicit, fail-closed result.
- **Recovery data:** exact local file copies remain separate from redacted audit
  logs. They may contain credentials; keep storage private, encrypted at the OS
  level when needed, and delete obsolete snapshots/recovery directories.
  Redacting recovery copies would prevent exact restoration.
- **Checksums:** retain the existing FNV checksum format for compatibility and
  accidental-corruption checks. It is not cryptographic authentication. A local
  attacker who can rewrite a manifest and its blobs is outside this guarantee.
- **Input privacy:** capture only event types, never key values, window titles,
  coordinates, or focused-control text. Reliable sensitive-field classification
  is not possible using window titles. A Win32 message pump delivers hooks and
  foreground events without focus polling; bounded queues report metadata loss.
- **Process capture:** drain both pipes concurrently with bounded retained output.
  Windows children start suspended, enter a kill-on-close Job Object, then resume.
  Only stdin/stdout/stderr handles are inherited. Unix children use a process
  group. Descendants are terminated when the command exits or times out.
  Deadline waits use 10 ms checks because the shared standard-library child
  interface has no portable timed wait; file watching still uses 500 ms scans.
- **Verification:** preserve on-disk order and reject malformed records, wrong
  identity/sequence, duplicate headers, count mismatches, records after the
  footer, and missing footer on `verify`. Browsing an active session may omit
  the footer. This validates structure, not authenticity or capture completeness.
- **Compatibility:** Windows 11 x64 is the supported release target. The Rust
  lockfile is committed; no new package dependencies are introduced.
