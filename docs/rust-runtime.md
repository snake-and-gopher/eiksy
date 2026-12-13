# Rust runtime

The Rust runtime is the long-term implementation target. The existing Go/Wails application remains the production runtime until the Rust implementation reaches tested feature parity and release acceptance.

## Architecture

- `eiksy-core` owns domain models, application services, persistence, security policy, and integrations.
- `eiksy-cli` provides command-line entry points.
- `eiksy-tui` provides the terminal interface using ratatui and crossterm.
- Tauri is a thin desktop adapter over the same core services.
- The console application is the complete product; desktop UI is an additional presentation layer.

## Data boundaries

- Rust owns an independent data format and storage namespace.
- Workspace metadata is stored separately from encrypted secrets.
- Secrets never enter ordinary settings, workspace/session serialization, logs, audit records, or AI context.
- No Go/Wails data import, key reuse, dual-write, or fallback is supported.

## Implementation phases

1. Rust workspace and core contracts.
2. Native encrypted secret storage using the OS credential store.
3. Explicit secure-storage initialize/unlock/lock/reset lifecycle.
4. SSH credential references and session authentication.
5. Shared application services and terminal-first workflows.
6. Tauri desktop adapter and release acceptance.

Vault and KeePass remain external credential providers. The local encrypted store is not a replacement for them.
