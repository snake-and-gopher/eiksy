# GSSAPI backend spike

This isolated crate pins the `russh` GSSAPI extension-point API in workspace CI.
It is intentionally not linked into `eiksy-core`; the production SSH transport
remains unchanged until native providers and end-to-end tests pass.

## Linux provider

On Linux, `LinuxGssapiProvider` uses the system GSS-API implementation through
`libgssapi` (MIT Kerberos or Heimdal). It supports the Kerberos V5 mechanism
only and builds the SSH service name as `host@<canonical-hostname>`.

The provider:
- Uses the current process's default GSS credentials. The system GSS-API
  resolves the configured default credential cache; this crate never reads,
  parses, copies, or persists cache files.
- Requests mutual authentication, integrity, replay detection, and sequence
  protection. Delegation is not requested.
- Generates the RFC 4462 MIC from the completed GSS security context.
- Runs synchronous GSS-API operations on Tokio's blocking pool.
- Returns sanitized errors rather than raw GSS diagnostics or token material.

Linux builds require GSS-API development headers and a `pkg-config` entry
(for example, `libkrb5-dev` on Debian/Ubuntu). A valid Kerberos ticket must
already be available to the process for a real authentication exchange.

## Platform-neutral contract

- Windows providers will use the current logon session through SSPI; they must
  never persist passwords.
- The adapter rejects server-selected mechanism OIDs that were not advertised.
- Providers must request integrity protection and keep delegation disabled by
   default unless a separately reviewed policy explicitly enables it.

The adapter is exercised with a fake provider in unit tests. Linux unit tests
cover provider construction and mechanism advertisement, but do not replace an
integration test against a live SSH server configured for
`gssapi-with-mic`.

No production transport changes are permitted until native providers and an
end-to-end exchange pass integration tests on the supported platforms.
