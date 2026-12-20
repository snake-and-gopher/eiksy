# ADR 0019 — Rust-only runtime and Tauri shell

The desktop and console call a shared Rust application core. The legacy runtime and bindings are removed, along with its build and test jobs; release pipelines build Rust binaries. Password-wrapped OS keyring storage and typed AI approvals are core responsibilities. Explicit acceptance gaps are documented in the release checklist, not hidden behind legacy fallbacks or insecure substitutes.
