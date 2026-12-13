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

New runtime capabilities are implemented in Rust. The Rust runtime is a clean start and does not preserve Go data formats, credential formats, keyring identifiers or import behavior. There are no compatibility shims, dual writes or automatic data conversion.

The existing Go application remains independently usable while Rust capabilities are developed. It is not a source of data for the Rust runtime and does not share mutable state with it. Go is removed from the product only after Rust feature parity and release acceptance are demonstrated.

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

### 7. Data ownership

The Rust runtime owns a new, independent workspace and secure-storage format. It starts empty and does not read, import, convert or write Go-owned files or credentials. Schema versioning applies only to Rust-owned data and does not imply cross-application migration.

## Consequences

- One implementation of product behavior and security policy.
- A fully capable console product rather than a local-only sidecar.
- Desktop becomes another client of the same application services.
- Go and Rust can be developed independently without competing writes or implicit data conversion.
- TUI and desktop have separate presentation/testing concerns.

## Release gate

The Go runtime is removed only when Rust has documented feature parity, unit/integration/security tests, cross-platform CI and release acceptance. No data-migration or backward-compatibility gate is required.
