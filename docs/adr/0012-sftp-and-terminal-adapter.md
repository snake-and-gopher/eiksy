# ADR-0012: SFTP facade and local SSH terminal adapter

- Status: Accepted
- Date: 2026-12-13

## Context
The core owns authenticated SSH sessions and a worker-backed interactive shell. The console needs a local terminal adapter, while file transfer needs a bounded API reusable by TUI and future Tauri clients.

## Decision
- Keep SFTP calls in eiksy-core behind a small SftpClient facade.
- Bound remote path length and in-memory file transfers; expose generic errors rather than raw libssh2 errors.
- Keep SFTP synchronous; callers must run it away from the terminal event loop.
- Add a crossterm adapter that owns local raw-mode lifetime, maps keyboard input to SSH bytes, forwards resize events and renders remote output.
- Profile selection, secure-store unlock, host-key approval and connection orchestration remain application workflow responsibilities.

## Consequences
The terminal adapter can attach to a shell created by core, and SFTP is available to all adapters. ProxyJump and GSSAPI execution are not implemented by this decision.
