# Rust runtime

The permanent architecture decision is [ADR-0005](adr/0005-rust-runtime-and-terminal-first-product.md).

## Product direction
Eiksy is being rebuilt as a native Rust application. This is a clean start, not a compatibility port:
- No import from the Go/Wails application's files or databases.
- No support for the Go secure-storage envelope or its keyring identifiers.
- No automatic conversion, dual writes, compatibility shims or rollback to the old data format.
- The Rust runtime owns a new workspace and a newly designed secure-storage format.
- Existing Go releases remain usable as a separate application while Rust capabilities are developed. They do not share mutable state with Rust.
The Rust workspace starts empty. Users configure connection profiles, settings and credentials in the Rust application.

## Architecture
Build one complete Rust application core and make every interface a client of it. The console is the first complete client; Tauri desktop follows on the same services.
    crates/
      eiksy-core/  # domain models, application services and security boundaries
      eiksy-cli/   # process entry point and scriptable commands
      eiksy-tui/   # ratatui + crossterm presentation
      eiksy-desktop/ # future Tauri adapter
UI layers must not own business logic, authorization, credential handling, transport internals or command policy. CLI/TUI and desktop call the same Rust application services.

## Implementation phases
- [x] Establish Cargo workspace, core error contract, CLI entry point and ratatui/crossterm TUI shell.
- [x] Define native session/settings models and a versioned Rust-owned workspace document.
- [x] Design and implement the first Rust-native encrypted secret-store foundation and OS keyring adapter.
- [x] Add the core secure-store lifecycle (initialize, unlock, lock and explicit reset).
- [x] Add SSH credential references and secure resolution at the session connection boundary.
- [x] Implement SSH transport, host-key verification and password/key/agent authentication.
- [x] Add cooperative background-operation primitives and an interactive SSH PTY worker.
- [x] Parse common OpenSSH Host/User/HostName/Port/IdentityFile/ProxyJump/GSSAPI settings for import.
- [x] Add bounded core SFTP operations and a crossterm SSH terminal adapter.
- [x] Expose an interactive TUI SFTP browser with remote navigation and bounded file upload/download.
- [x] Persist bounded session launch history, show each profile's last successful SSH connection, and provide a recent-session history view in the TUI.
- [x] Add a shared in-memory runtime-session lifecycle registry with validated connect/disconnect/reconnect/close transitions.
- [x] Convert imported OpenSSH aliases into native Rust profiles and resolve ProxyJump route plans.
- [x] Execute validated ProxyJump routes through chained authenticated SSH sessions and bounded loopback forwarding workers (direct fallback is explicitly forbidden).
- [x] Implement the core-owned multi-session runtime and explicit attach/detach contracts for SSH shell and SFTP resources, including view switching with preserved SFTP state (see [ADR-0014](adr/0014-multi-session-runtime-ownership.md)).
- [x] Add native Kerberos/GSSAPI authentication using Linux GSSAPI and Windows SSPI via russh, including shell, SFTP, and ProxyJump ([ADR-0017](adr/0017-native-kerberos-runtime.md)). Linux live integration and cross-platform CI pass; Windows domain interoperability still requires a real AD acceptance test.
- [x] Integrate profile selection, explicit secure-store lifecycle, authentication configuration, automatic SSH config refresh, ProxyJump editing and host-key approval into the TUI ([ADR-0018](adr/0018-console-profile-credentials.md)).
- [ ] Deliver a complete console workflow: sessions, terminal, files and command mode.
- [ ] Port AI providers, conversation state, tools, policy, approval and audit.
- [ ] Build the Tauri desktop adapter over the same application services.
- [ ] Demonstrate feature parity, cross-platform acceptance and release readiness; retire the Go/Wails runtime.

## Workspace data
The Rust application stores non-secret profile metadata and settings in its own versioned workspace.json. Secret values are not accepted by workspace models and must be stored through the dedicated secure-storage service.
The workspace writer uses atomic replacement, bounded reads, schema validation and restrictive Unix directory permissions. Schema versions describe the Rust format only; they are not migration hooks for the Go application.
SSH profiles store only an authentication method and opaque secret references. Passwords, private-key bytes and private-key passphrases are resolved only when preparing a connection attempt. Workspace validation rejects missing, malformed or method-incompatible references.

## Secure storage
The encrypted-store primitive is documented in [ADR-0006](adr/0006-rust-native-secure-storage.md). It stores encrypted records in secrets.v1 and stores the independent random encryption key in the operating-system credential store. It fails closed when the OS credential store is unavailable.
The lifecycle manager is documented in [ADR-0007](adr/0007-secure-storage-lifecycle.md). It owns initialize, unlock, lock and destructive reset behavior for CLI/TUI and Tauri. Recovery and backup are not implemented; reset requires an explicit confirmation phrase and permanently discards local secrets.
SSH credential resolution is documented in [ADR-0008](adr/0008-ssh-credential-references.md). Resolved authentication material is held in zeroizing buffers, is not Clone/Debug/Serialize, and is not retained in profile or workspace state.
The SSH transport is documented in [ADR-0009](adr/0009-rust-ssh-transport.md). It verifies pinned host keys before authentication and returns unknown keys for explicit approval; changed keys are rejected. It uses a blocking transport, so application services must not run connection establishment on the TUI event loop.
Background-operation and interactive-shell boundaries are documented in [ADR-0010](adr/0010-ssh-operation-runtime-and-shell.md). A shell owns its SSH channel on a dedicated worker thread. Its event stream contains terminal bytes and safe lifecycle events, never credentials or raw libssh2 errors. Cancellation is cooperative; blocking transport setup remains bounded by connection/I/O timeouts.
The OpenSSH configuration parser is documented in [ADR-0011](adr/0011-openssh-config-import.md). It parses a deliberately bounded subset of config directives without executing commands or following Include files. ProxyJump and explicit GSSAPI authentication are now acted on by the core connection service.
SFTP and the local terminal adapter are documented in [ADR-0012](adr/0012-sftp-and-terminal-adapter.md). SFTP is bounded and exposes only safe errors; the crossterm adapter owns local terminal mode and translates keyboard/resize events without handling credentials or transport internals. Native OpenSSH profile import, ProxyJump route planning and the core connection orchestration boundary are documented in [ADR-0013](adr/0013-ssh-profile-import-and-connection-service.md). Imported identity-file paths remain metadata; no private-key material is imported. ProxyJump execution uses one bounded loopback forwarding worker per hop. Each hop is authenticated and host-key checked independently before its credentials are used; the final session owns the tunnel guards so upstream sessions remain alive. Forwarding buffers are bounded and the loopback endpoint is claimed before its accept worker starts. Direct fallback remains forbidden. Multi-session ownership and view attachment semantics are documented in [ADR-0014](adr/0014-multi-session-runtime-ownership.md).

## Development
Install the stable Rust toolchain (the repository pins the channel to stable).
    cargo fmt --all -- --check
    cargo test --workspace
