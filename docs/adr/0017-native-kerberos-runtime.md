# ADR-0017: Native Kerberos transport in the Rust runtime

- Status: Implemented, pending CI and Windows domain acceptance
- Date: 2026-12-20

## Decision

Keep libssh2 for agent, password and private-key connections. Route the
explicit `gssapi` profile method through russh RFC 4462 on Linux and Windows.
The Linux provider uses the system GSS-API default cache; Windows requests
outbound credentials from the Kerberos security package via SSPI using the
current logon identity. Windows does not use the Negotiate package or NTLM.
Other operating systems report the capability unavailable.

Both backends share the existing application-owned known-hosts store and
explicit trust flow. A changed key fails closed. A certificate is not
accepted as a raw host pin. For every hop the target hostname and port, not
the loopback forwarding socket, identify the server. Authentication never
falls back to a different profile method, reads the credential vault for
GSSAPI, or requests credential delegation.

The native transport hosts a Tokio runtime in the core connection, and shell,
SFTP and direct-tcpip workers remain application-owned. The TUI does not
handle native credentials, protocol messages or platform APIs. SFTP transfers
retain the 16 MiB limit. Directory creation requests mode 0700 atomically.

## Configuration

For a new import from OpenSSH configuration:

```sshconfig
Host corporate
    HostName server.example.test
    User operator
    GSSAPIAuthentication yes
```

An explicit `GSSAPIAuthentication yes` selects the GSSAPI-only profile method
in Eiksy (unlike OpenSSH's general method-enable switch). Existing saved
profiles retain their prior explicit authentication method on refresh; set
their `authentication_method` to `gssapi` and clear credential references if
you intend to switch them. Linux requires the native Kerberos/GSSAPI library
and a valid default ticket cache. Windows requires a usable Kerberos logon
session and a correctly registered service principal. No Kerberos password
is stored by Eiksy.

## Acceptance

- Linux: the KDC/OpenSSH integration job runs the prior isolated RFC 4462
  test and the core runtime test for unknown/changed pins, shell input and
  resize, SFTP operations, and a GSSAPI ProxyJump route.
- Windows: hosted CI compiles and runs workspace/provider unit tests.
  A live domain test is not supplied by a hosted runner; Windows
  interoperability is not considered proven until the same core integration
  test passes using a domain user's Kerberos context against a compatible
  OpenSSH GSSAPI server.
- To run that live test from a domain-joined Windows host, set
  `EIKSY_GSSAPI_SSH_E2E=1`, `EIKSY_GSSAPI_SSH_HOST` (canonical server
  hostname), `EIKSY_GSSAPI_SSH_PORT`, `EIKSY_GSSAPI_SSH_USER`,
  `EIKSY_GSSAPI_SSH_HOST_KEY` (public host-key line), and
  `EIKSY_GSSAPI_SSH_REMOTE_DIR` (a writable directory on the SSH server).
  Run `cargo test -p eiksy-core --test kerberos_runtime -- --ignored`.
  The test requires server permission to forward to its own SSH endpoint.

The original libssh backend experiment is not the production direction.
Do not remove libssh2 until the non-GSSAPI methods and operations have a
proven replacement.
