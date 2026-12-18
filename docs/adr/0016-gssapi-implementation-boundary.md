# ADR-0016: GSSAPI implementation boundary and backend spike

- Status: Proposed
- Date: 2026-12-18

## Context

ADR-0015 identified libssh as a possible synchronous SSH backend. A closer API review found an important integration gap:

- `libssh-rs` exposes the `AuthMethods::GSSAPI_MIC` capability flag.
- Its safe `Session` API does not expose a GSSAPI authentication method.
- The underlying `libssh-rs-sys` bindings expose `ssh_userauth_gssapi`, but the safe wrapper keeps its native session handle private. Calling the raw function therefore requires either a maintained wrapper/fork or owning the native session through a separate FFI layer.

The existence of a native symbol is not sufficient evidence that the current Rust transport can use it safely.

By comparison, `russh` exposes `authenticate_gssapi_with_mic` and a `GssapiAuthenticator` extension point. This is a more explicit Rust integration boundary, but it is asynchronous and does not itself provide the operating-system Kerberos credential provider.

## Direction for the implementation spike

Evaluate a small, isolated `russh`-based GSSAPI prototype before changing production transport code.

The prototype must answer:

1. Can a Unix authenticator use the current process Kerberos credential cache without reading or copying ticket files?
2. Can a Windows authenticator use the current logon session through SSPI without prompting for or persisting a password?
3. Can the GSSAPI context exchange and MIC be completed using the mechanism OID negotiated by the SSH server?
4. Can the existing core-owned worker model safely host the async transport without moving business logic into the TUI?
5. Can strict host-key verification happen before GSSAPI authentication, including through ProxyJump?
6. Can the implementation disable delegation by default and expose a sanitized error contract?
7. What is the smallest migration boundary that preserves password, key, agent, shell, SFTP and ProxyJump behavior?

Do not add a GSSAPI profile option or claim Kerberos support until both platform credential providers and the end-to-end SSH exchange are demonstrated.

## Alternatives

### Keep libssh-rs and add a narrow native wrapper

This may preserve a blocking transport model, but it introduces a maintained FFI boundary or fork around the opaque session handle. The spike must include memory ownership, thread-safety, native library feature detection and Windows SSPI linking.

### Use russh with platform GSSAPI providers

This provides a first-class GSSAPI authentication hook, but requires an async transport adapter and platform-specific authenticator implementations. The prototype must establish whether this can be integrated without rewriting unrelated application services.

### Spawn the system ssh executable

Rejected as a permanent architecture. It would split transport ownership, complicate shell/SFTP lifecycle and ProxyJump management, and introduce a second process protocol.

## Acceptance gate

The spike is successful only when CI compiles the selected approach on Linux and Windows, automated tests cover provider selection and failure behavior, and a controlled integration environment demonstrates actual `gssapi-with-mic` authentication on both platforms.

Until then, the existing `ssh2` transport remains unchanged and Kerberos remains unavailable in the Rust runtime.

## References

- RFC 4462: SSH GSS-API authentication and `gssapi-with-mic`.
- `libssh-rs` API: GSSAPI capability flag and exported low-level bindings.
- `russh` API: `authenticate_gssapi_with_mic` and `GssapiAuthenticator`.
