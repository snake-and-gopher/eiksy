# GSSAPI backend spike

This isolated crate pins the `russh` GSSAPI extension-point API in workspace CI.
It is intentionally not linked into `eiksy-core` and does not provide
Kerberos authentication yet.

The next prototype step is to implement and test platform authenticators:
- Unix: use the current process credential cache through a maintained GSS-API
  binding; never parse or copy ticket-cache files.
- Windows: use the current logon session through SSPI; never persist passwords.
- Both: validate the server-selected mechanism against the offered OIDs,
  require integrity protection for the RFC 4462 MIC, disable delegation by
  default, and sanitize provider errors.

No production transport changes are permitted until the platform providers
and end-to-end `gssapi-with-mic` exchange pass integration tests.
