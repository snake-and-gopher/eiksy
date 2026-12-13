# Rust migration plan

The permanent architecture decision is ADR-0005.

## Guiding rule

Build one complete Rust application core and make every interface a client of it. The console is the first complete client; Tauri desktop follows on the same services. Do not port UI screens before the underlying use cases and security boundaries exist.

## Phases

- [x] Establish Cargo workspace, core error contract, CLI entry point and ratatui/crossterm TUI shell.
- [ ] Map existing Go packages and persisted data to Rust domain/application boundaries.
- [ ] Implement versioned configuration and data compatibility/migration.
- [ ] Port secure storage and credential-provider boundaries.
- [ ] Port SSH authentication, SSH config import, ProxyJump, Kerberos and session lifecycle.
- [ ] Port SFTP and remote file operations.
- [ ] Deliver a complete console workflow: sessions, terminal, files and command mode.
- [ ] Port AI providers, conversation state, tools, policy, approval and audit.
- [ ] Build the Tauri desktop adapter over the same application services.
- [ ] Demonstrate feature parity, cross-platform acceptance and rollback; then retire Go.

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
    cargo run -p eiksy-cli
    cargo run -p eiksy-cli -- --help

The Rust workspace is additive during migration. Existing Go/Wails builds and release workflows remain in place until the migration gates in ADR-0005 are met.
