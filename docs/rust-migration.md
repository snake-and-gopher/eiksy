# Rust migration plan

The permanent architecture decision is [ADR-0005](adr/0005-rust-runtime-and-terminal-first-product.md).

## Guiding rule

Build one complete Rust application core and make every interface a client of it. The console is the first complete client; Tauri desktop follows on the same services. Do not port UI screens before the underlying use cases and security boundaries exist.

## Phases

- [x] Establish Cargo workspace, core error contract, CLI entry point and ratatui/crossterm TUI shell.
- [x] Define secret-free Rust session/settings models and a read-only legacy JSON inspection path.
- [x] Add versioned Rust workspace persistence and an explicit, non-overwriting import of ordinary legacy metadata.
- [x] Map the legacy Go secure-storage v1 cryptographic envelope in Rust (codec only; no database/keyring access or credential migration).
- [x] Add shared Go/Rust golden vectors for wrapped master keys and encrypted secret records.
- [x] Add a bounded, read-only SQLite adapter for fetching individual encrypted legacy secret envelopes.
- [x] Add an explicit unlock/decrypt service behind an injected, read-only keyring capability.
- [ ] Implement and verify native OS keyring compatibility on Windows, macOS and Linux.
- [ ] Connect verified platform keyring adapters to the legacy unlock service.
- [ ] Port secure storage and credential-provider boundaries.
- [ ] Port SSH authentication, SSH config import, ProxyJump, Kerberos and session lifecycle.
- [ ] Port SFTP and remote file operations.
- [ ] Deliver a complete console workflow: sessions, terminal, files and command mode.
- [ ] Port AI providers, conversation state, tools, policy, approval and audit.
- [ ] Build the Tauri desktop adapter over the same application services.
- [ ] Demonstrate feature parity, cross-platform acceptance and rollback; then retire Go.

## Legacy data inspection and import

Inspect legacy files without writing anything:

    eiksy migrate inspect --from ~/.eiksy

Explicitly create a new Rust workspace from non-secret metadata:

    eiksy migrate import --from ~/.eiksy --to ~/.eiksy-rust

The import reads only sessions.json and settings.json, applies legacy defaults, validates profile IDs and file sizes, and creates workspace.json with schemaVersion: 1. Creation refuses to overwrite an existing Rust workspace. The legacy directory is never modified. Passwords, tokens, passphrases, secret-presence flags, AI conversations and secrets.db are not imported; the OS keyring is never accessed.

## Legacy secure-storage v1 format

The Go implementation currently uses:

- Argon2id v1.3 to derive a 32-byte wrapping key (3 iterations, 64 MiB, 4 lanes, 16-byte salt).
- XChaCha20-Poly1305 with a 24-byte nonce and no additional authenticated data.
- Standard padded Base64 inside JSON records with version 1.
- A wrapped master-key record in the OS keyring under service `eiksy`, account `master-key`.
- Encrypted secret envelopes in SQLite table `secrets(name TEXT PRIMARY KEY, value TEXT NOT NULL)`.

The Rust secure-storage module implements the cryptographic envelope. Go and Rust tests share fixed golden vectors for both record types and the derived Argon2id key. The codec validates versions and input lengths, and uses zeroizing buffers for derived and unwrapped keys.

The legacy SQLite adapter opens an existing database with SQLite READ_ONLY flags, validates the exact legacy table shape, and retrieves one encrypted value by key. It does not enumerate keys, create files, change schema, decrypt values, or write. Database and record sizes are bounded.

The explicit legacy unlock service accepts an injected keyring capability. Only calling its unlock operation reads the single `eiksy/master-key` item; the service then decrypts individual named records on demand. The in-memory master key and returned plaintext use zeroizing buffers, and locking clears the key. The service has no write or key-enumeration API. Native OS keyring adapters are deliberately not connected yet: platform behavior and compatibility with Go's keyring backends must be verified before enabling them. Until then, the Go application remains authoritative and no automatic credential import or migration is performed.

## Workspace

    crates/
      eiksy-core/  # UI-independent contracts and domain types
      eiksy-cli/   # process entry point and scriptable commands
      eiksy-tui/   # ratatui + crossterm presentation

The Rust workspace file contains only ordinary session metadata and non-secret settings. It is written through a temporary file and atomically persisted; on Unix the workspace directory is restricted to owner access and the file is created with owner-only permissions. The schema version is checked when opening a workspace.

Split application, security and infrastructure into crates as concrete use cases arrive. Introduce the Tauri desktop crate when it can call real Rust application services; avoid a placeholder shell disconnected from working capabilities.

## Development

Install the stable Rust toolchain (the repository pins the channel to stable).

    cargo fmt --all -- --check
    cargo test --workspace
    cargo run -p eiksy-cli -- migrate inspect --from ~/.eiksy
    cargo run -p eiksy-cli -- migrate import --from ~/.eiksy --to ~/.eiksy-rust

The Rust workspace is additive during migration. Existing Go/Wails builds and release workflows remain in place until the migration gates in ADR-0005 are met.
