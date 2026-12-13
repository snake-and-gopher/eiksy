# ADR-0008: SSH credential references and resolution

- Status: Accepted
- Date: 2026-12-13
- Related: ADR-0005, ADR-0006, ADR-0007

## Context

Session profiles are persisted in the ordinary Rust workspace. They need to describe how an SSH connection authenticates without containing passwords, private keys or key passphrases. The encrypted secret store and its lifecycle are now available in the core.

## Decision

SSH profiles persist an authentication method and opaque secret references only:

- **Agent** delegates to the local SSH agent and carries no secret references.
- **Password** references one password record in the Rust encrypted store.
- **PrivateKey** references private-key bytes and may separately reference a key passphrase.

Workspace validation rejects missing, malformed and method-incompatible references. References are bounded identifiers, not paths or secret values.

Immediately before a connection attempt, the core resolver reads the referenced values from an unlocked SecureStorageManager and returns a short-lived ResolvedSshAuthentication. Secret buffers use zeroizing wrappers. The resolved type is intentionally not Clone, Debug or serializable and provides no bulk-export operation.

A locked store, absent secret, invalid reference or non-SSH profile fails closed. There is no fallback to inline profile credentials, environment variables, legacy Go storage or unauthenticated password/key modes.

The resolver is the security boundary between persisted profile metadata and the future SSH transport. It performs no network I/O; the next implementation phase will consume this short-lived material in the Rust SSH transport.

## Consequences

- Workspace and session history remain free of credential values.
- Password and key material are loaded only when a connection is being prepared.
- Private-key passphrases are separate secret records.
- CLI/TUI and Tauri use the same core resolver.
- Vault and KeePass remain separate external credential providers; their provider integrations are not implemented by this local-store resolver.

## Validation

- Agent authentication requires no secure store.
- Password and private-key references resolve only while unlocked.
- Missing or malformed references are rejected.
- Private-key passphrase resolution is independent.
- Locked-store access fails closed.
- Serialized profile data contains references, never secret values.
