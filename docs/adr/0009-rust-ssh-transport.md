# ADR-0009: Rust-native SSH transport and host-key trust

- Status: Accepted
- Date: 2026-12-13

## Context

The Rust runtime now has native encrypted secret storage, an explicit storage lifecycle, and SSH credential references resolved into short-lived zeroizing buffers. The next boundary is the actual SSH connection. It must be shared by CLI/TUI and the future Tauri adapter, and it must not authenticate to an unverified server.

## Decision

Use the `ssh2` Rust crate (libssh2) as the first blocking SSH client transport in `eiksy-core`.

- TCP connect, SSH handshake and authentication happen in the shared core.
- Connection and I/O timeouts are explicit.
- Host keys are checked against an application-owned OpenSSH-format known-hosts file before any password, private key or agent authentication is attempted.
- Unknown keys produce a non-serializable observation with a SHA-256 fingerprint. The caller must obtain explicit user approval and then pass that observation to the pinning API.
- Changed keys are rejected. The pinning API cannot replace a conflicting existing key.
- Known-hosts files and parent directories receive restrictive Unix permissions.
- Passwords, private keys and passphrases are passed from the existing zeroizing credential resolver directly to libssh2 and are never included in errors or logs.
- The authenticated transport object owns the socket/session and exposes the underlying SSH session only to core application services.

## Consequences

The transport is blocking and must be called off the TUI event loop. A future async application service may isolate it on a worker thread without moving transport or credential logic into the UI. Interactive shell, SFTP, ProxyJump and advanced SSH config remain separate follow-up capabilities.

The first implementation supports agent, password and PEM private-key authentication. Password/private-key inputs must be UTF-8 text because the selected libssh2 API accepts strings. Unsupported key encodings fail closed.

## Security invariants

1. Host-key verification always precedes authentication.
2. Unknown keys are never trusted automatically.
3. Changed keys cannot be silently accepted or overwritten.
4. Resolved credentials are not copied into persistent/session state.
5. Transport errors do not include credential values.
