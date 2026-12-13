# Rust migration plan

The permanent architecture decision is [ADR-0005](adr/0005-rust-runtime-and-terminal-first-product.md).

## Guiding rule

Build one complete Rust application core and make every interface a client of it. The console is the first complete client; Tauri desktop follows on the same services. Do not port UI screens before the underlying use cases and security boundaries exist.

## Phases

- [x] Establish Cargo workspace, core error contract, CLI entry point and ratatui/crossterm TUI shell.
- [x] Define secret-free Rust session/settings models and a read-only legacy JSON inspection path.
- [ ] Map remaining Go domain types and persisted AI/workspace state to Rust contracts.
- [ ] Design versioned Rust persistence and a reversible import transaction for ordinary metadata.
- [ ] Define and test secure-store/keyring compatibility before any credential migration.
- [ ] Port secure storage and credential-provider boundaries.
- [ ] Port SSH authentication, SSH config import, ProxyJump, Kerberos and session lifecycle.
- [ ] Port SFTP and remote file operations.
- [ ] Deliver a complete console workflow: sessions, terminal, files and command mode.
- [ ] Port AI providers, conversation state, tools, policy, approval and audit.
- [ ] Build the Tauri desktop adapter over the same application services.
- [ ] Demonstrate feature parity, cross-platform acceptance and rollback; then retire Go.

## Legacy data inspection

The first migration tool is deliberately read-only:

    eiksy migrate inspect --from ~/.eiksy

It reads only `sessions.json` and `settings.json`, applies file-size and profile-ID validation, and prints a metadata summary. It does not write Rust data, modify legacy files, open `secrets.db`, access the OS keyring, or import AI state. Passwords, tokens, passphrases and secret-presence flags are not part of the Rust metadata models.

## Workspace

    crates/
      eiksy-core/  # UI-independent contracts and domain types
      eiksy-cli/   # process entry point and scriptable commands
      eiksy-tui/   # ratatui + crossterm presentation

Split application, security and infrastructure into crates as concrete use cases arrive. Introduce the Tauri desktop crate when it can call real Rust application services; avoid a placeholder shell disconnected from working capabilities.

## Development

Install the stable Rust toolchain (the repository pins the channel to stable).

    cargo fmt --all -- --check
    cargo test --workspace
    cargo run -p eiksy-cli -- migrate inspect --from ~/.eiksy

The Rust workspace is additive during migration. Existing Go/Wails builds and release workflows remain in place until the migration gates in ADR-0005 are met.
