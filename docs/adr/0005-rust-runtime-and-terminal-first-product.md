# ADR-0005: Rust runtime and terminal-first product architecture

- Status: Accepted
- Date: 2026-12-13
- Scope: Eiksy runtime, CLI/TUI and desktop application
- Supersedes: implementation-language and TUI-framework decisions in ADR-0001
- Related: architecture.md, product-contract.md

## Context

Eiksy has grown across a Go/Wails desktop application and a separate Go local-agent CLI. The product needs one coherent runtime and one security model across console and desktop experiences. The console should be a complete, first-class way to use Eiksy; desktop should add graphical presentation, not a second implementation of product capabilities.

## Decision

### 1. Rust is the implementation language for the new runtime

New runtime capabilities are implemented in Rust. The existing Go application remains operational during migration and is removed only after feature parity, data migration and release acceptance are demonstrated.

Migration is incremental. Go and Rust may coexist during transition, but must not silently create competing sources of truth for user data.

### 2. One application core, multiple presentation adapters

The target dependency direction is:

    eiksy-core / application services
             /                 \
            /                   \
      CLI + TUI             Tauri desktop
   ratatui + crossterm      web frontend

Both adapters invoke the same Rust application services. They share domain behavior, authorization, capability checks, credential handling, execution policy, audit and normalized events/errors.

TUI and desktop frontend are not security boundaries. They must not implement independent authorization or access transport/storage internals directly.

### 3. Console is the primary product surface

The console is not a reduced local-only agent. It must ultimately provide the complete Eiksy Think → Connect → Operate workflow, including remote SSH/SFTP, AI, credential providers, approvals and audit.

The CLI supports interactive TUI workflows and scriptable command mode. The TUI uses ratatui + crossterm. Framework types remain inside the presentation crate and never leak into core/application contracts.

### 4. Desktop uses Tauri

The desktop application uses Tauri with a web frontend for presentation. Tauri commands are a thin adapter over the same Rust application services used by CLI/TUI.

The desktop adapter may own platform integration and presentation concerns (window lifecycle, OS dialogs, notifications and rendering), but not product policy or business logic.

### 5. Core boundaries

The Rust workspace evolves around these responsibilities:

| Area | Responsibility |
| --- | --- |
| Core/domain | Typed domain models, identifiers, errors and capability contracts |
| Application | Use cases, orchestration, authorization and normalized events |
| Infrastructure | SSH/SFTP, AI providers, persistence and OS integrations |
| Security | Secret ownership, policy, approval and audit invariants |
| CLI | Argument parsing, command mode and process lifecycle |
| TUI | ratatui/crossterm rendering, input and view state |
| Desktop | Tauri lifecycle, IPC and graphical presentation |

Split crates as concrete use cases arrive; avoid empty abstraction crates without a real owner or use case.

### 6. Security invariants are preserved

- UI and AI are never the authorization boundary.
- Secrets stay out of ordinary application state, logs, audit and AI context.
- All command execution goes through one policy-enforced application path.
- Sensitive operations require explicit approval according to policy.
- Results and errors are bounded and normalized.
- Security-relevant operations use centralized audit behavior.

No frontend may call SSH/SFTP transports, secure storage implementations or command executors directly.

### 7. Data compatibility

Existing user data must not be discarded or silently reset. Before replacing a Go-owned store, Rust must define a versioned migration, validate it against representative existing data and preserve a rollback/recovery path.

During coexistence, each data store has an explicit owner. Avoid dual writes unless a tested consistency protocol requires them.

## Consequences

- One implementation of product behavior and security policy.
- A fully capable console product rather than a local-only sidecar.
- Desktop becomes another client of the same application services.
- Migration is incremental; Go remains until parity, migration and rollback gates pass.
- TUI and desktop have separate presentation/testing concerns.

## Migration gates

Go components are removed only when each Rust replacement has documented feature parity, unit/integration/security tests, validated data migration where applicable, cross-platform CI and release acceptance with rollback/recovery documented.
