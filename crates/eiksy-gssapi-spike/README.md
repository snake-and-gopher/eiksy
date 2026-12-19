# GSSAPI backend spike

This isolated crate pins the `russh` GSSAPI extension-point API in workspace CI.
It is intentionally not linked into `eiksy-core` and does not provide
Kerberos authentication yet.

It now defines a platform-neutral adapter contract:
- Unix providers can use the current process credential cache through a
  maintained GSS-API binding; they must never parse or copy ticket-cache files.
- Windows providers can use the current logon session through SSPI; they must
  never persist passwords.
- The adapter rejects server-selected mechanism OIDs that were not advertised.
- Providers must request integrity protection so the RFC 4462 MIC is generated,
  keep delegation disabled by default, and sanitize provider errors.

The adapter is exercised with a fake provider in unit tests. This verifies
negotiation and dispatch only; it does not simulate or claim Kerberos support.
No production transport changes are permitted until native providers and an
end-to-end `gssapi-with-mic` exchange pass integration tests.
