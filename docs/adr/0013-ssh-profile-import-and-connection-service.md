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
- Execute each validated ProxyJump hop through an authenticated SSH session and a
  dedicated bounded loopback forwarding worker. The next hop connects through that
  worker; direct destination fallback is forbidden.
- Verify and pin each hop independently using its own host identity before using
  that hop's credentials. The final authenticated session owns all upstream tunnel
  guards so their SSH sessions outlive the forwarding chain.
- Keep forwarding off the UI thread, bound in-flight buffers, and stop workers when
  the final session is dropped.
- The low-level direct transport rejects profiles with ProxyJump metadata.
  UI layers must handle the typed host-key approval result from core.

## Consequences

OpenSSH aliases become persistable Rust workspace profiles without importing
secret material. Direct and chained SSH connection orchestration share one
application-level entry point. Each jump hop has independent host-key verification
and authentication; forwarding is bounded and owned by the final session.
