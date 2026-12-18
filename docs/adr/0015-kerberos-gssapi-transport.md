# ADR-0015: Kerberos/GSSAPI transport capability

- Status: Proposed
- Date: 2026-12-18

## Context

The Rust SSH transport currently uses the `ssh2` crate backed by libssh2. The selected libssh2 API exposed by this dependency does not provide SSH `gssapi-with-mic` authentication. Adding a profile enum or importing OpenSSH's `GSSAPIAuthentication` option would therefore advertise a capability that the Rust connection service cannot perform.

Kerberos authentication is a required product capability on both Linux and Windows. It must use the operating system's existing credentials/ticket context; Eiksy must not collect, persist, or log Kerberos passwords or ticket material.

## Candidate direction

Evaluate replacing the low-level SSH implementation with libssh through the Rust `libssh-rs` bindings. The bindings expose the underlying `libssh` FFI and the GSSAPI authentication capability constants/functions. This is a candidate, not yet an accepted backend replacement.

The implementation spike must prove all of the following before the backend decision is accepted:

- Linux: build with GSSAPI enabled and authenticate using an existing MIT Kerberos or Heimdal ticket cache.
- Windows: build with GSSAPI/SSPI support and authenticate using the current Windows logon session.
- GSSAPI is explicitly requested; there is no silent fallback to password or agent authentication.
- The target SSH hostname, not a resolved IP address, is used for the Kerberos service principal.
- Host-key verification remains mandatory and happens before user authentication.
- Credential delegation is disabled by default and can only be enabled by an explicit future product setting.
- Authentication errors are sanitized and do not expose ticket contents, tokens, or native-library diagnostics containing secrets.
- Existing password, private-key, agent, ProxyJump, interactive shell and SFTP behavior retains parity.
- CI builds and tests the supported Linux and Windows targets. A build without GSSAPI support must report the capability as unavailable rather than pretending authentication is enabled.

## Constraints

- Do not shell out to an interactive `ssh` process as the permanent implementation. It would split transport ownership and make the existing core-owned shell, SFTP and ProxyJump workers dependent on a separate process protocol.
- Do not implement Kerberos by reading ticket-cache files or copying tickets into Eiksy storage.
- Do not enable credential delegation by default.
- Do not remove the existing `ssh2` backend until a replacement passes the parity and security checks above.

## Decision gate

The next implementation step is a small cross-platform build/authentication spike for the candidate libssh backend. If Linux and Windows cannot both use native credential contexts without fragile runtime dependencies, evaluate a separate platform-native authentication adapter behind one core contract before changing the production SSH transport.

## References

- RFC 4462 defines SSH GSS-API authentication, including `gssapi-with-mic`.
- `libssh-rs` provides Rust bindings to libssh and re-exports its low-level FFI.
- `ssh2` is a Rust binding to libssh2, a separate SSH implementation.
