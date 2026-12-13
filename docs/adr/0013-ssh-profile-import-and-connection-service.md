# ADR-0013: Native SSH profile import and connection orchestration

## Status

Accepted.

## Context

The Rust runtime can parse a bounded OpenSSH configuration subset and establish
an authenticated direct SSH session, but imported aliases are not yet native
workspace profiles. A profile carrying ProxyJump metadata must never be sent to
the direct transport and silently bypass its configured bastion.

## Decision

- Convert concrete OpenSSH Host aliases into Rust-owned SessionProfile values.
- Retain IdentityFile paths, GSSAPI preference and ProxyJump aliases as
  non-secret import metadata. Never read private-key bytes or copy credentials.
- Imported profiles default to SSH agent authentication. Users explicitly add
  passwords, private keys and passphrases to Rust secure storage and bind opaque
  secret references before selecting those methods.
- Resolve ProxyJump aliases against the imported profile catalog in connection
  order. Reject missing aliases, unsupported inline syntax, comma-separated
  jump lists and cycles.
- Route application connection attempts through the core connection service.
  It validates the route before resolving credentials.
- Until forwarding transport is implemented, a non-empty ProxyJump route fails
  closed; it must never fall back to a direct destination connection.
- The low-level direct transport rejects profiles with ProxyJump metadata.
  UI layers must handle the typed host-key approval result from core.

## Consequences

OpenSSH aliases become persistable Rust workspace profiles without importing
secret material. Direct SSH connection orchestration has one application-level
entry point. ProxyJump planning is testable and safe, but executing the
forwarding chain remains a separate implementation phase.
