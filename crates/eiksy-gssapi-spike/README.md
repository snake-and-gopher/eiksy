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


## Live Linux Kerberos context test

The ignored integration test exercises the real Linux initiator against a
GSS-API acceptor using the system Kerberos implementation. It requires a
reachable KDC, a client TGT in the process default credential cache, and a
keytab containing the `host/<canonical-hostname>` service principal.

```sh
EIKSY_GSSAPI_E2E=1 \
EIKSY_GSSAPI_HOST=ssh.example.test \
KRB5_KTNAME=FILE:/secure/path/host.keytab \
cargo test -p eiksy-gssapi-spike --test linux_kerberos_e2e -- --ignored
```

The test verifies that the initiator obtains credentials from the default
cache, establishes a mutual GSS context with the service keytab, and produces
a MIC that the acceptor verifies. It does not yet exercise SSH packet framing,
RFC 4462 mechanism-list encoding, or an actual `sshd`; those remain required
before production transport integration.


## Live OpenSSH RFC 4462 test

The ignored `linux_kerberos_ssh_e2e` test drives the actual `russh` client
through `authenticate_gssapi_with_mic` against OpenSSH. It verifies the SSH
server host key against an explicit OpenSSH public-key pin before sending
authentication data. The server must have GSSAPI enabled and a matching
`host/<canonical-hostname>` service principal in its keytab.

Obtain the server's public host key line from a trusted channel, for example
from the server console:

```sh
ssh-keygen -y -f /etc/ssh/ssh_host_ed25519_key
```

Acquire a client TGT into the process default credential cache, then run:

```sh
EIKSY_GSSAPI_SSH_E2E=1 \
EIKSY_GSSAPI_SSH_HOST=ssh.example.test \
EIKSY_GSSAPI_SSH_USER=alice \
EIKSY_GSSAPI_SSH_HOST_KEY='ssh-ed25519 AAAAC3...' \
EIKSY_GSSAPI_SSH_PORT=22 \
cargo test -p eiksy-gssapi-spike --test linux_kerberos_ssh_e2e -- --ignored
```

The test is intentionally ignored in normal CI because it requires an external
KDC, a provisioned client ticket, and an OpenSSH server. It is a protocol
integration gate only; it does not switch the production `ssh2` transport to
`russh`. A successful authentication proves the RFC 4462 exchange and MIC
were accepted by OpenSSH, while the host-key pin prevents this test client
from silently trusting an arbitrary server.
