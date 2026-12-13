# ADR-0007: Secure-storage lifecycle

- Status: Accepted
- Date: 2026-12-13

## Context

ADR-0006 defines an encrypted Rust-only secret store. The primitive must be managed through a lifecycle that is consistent across CLI/TUI and desktop. UI code must not own decrypted maps, key material, or security policy.

## Decision

The core exposes a UI-independent `SecureStorageManager` with four lifecycle operations:

- **Initialize** creates a new store and refuses to overwrite an existing store.
- **Unlock** opens the existing encrypted file and obtains its key only from the OS credential store.
- **Lock** drops the in-memory store, decrypted secret values, and master key.
- **Reset** is destructive, requires the exact confirmation phrase `RESET EIKSY SECURE STORAGE`, and removes the encrypted file and OS key.

The manager reports only `Uninitialized`, `Locked`, or `Unlocked`. It exposes per-reference get/set/delete operations and no secret enumeration or bulk export.

A missing OS key while the encrypted file exists is an error, not an invitation to initialize over the data. Recovery and backup are not implemented in this phase. Reset permanently discards local secrets.

## Consequences

- CLI/TUI and Tauri will call the same core lifecycle API.
- Secret values remain outside workspace metadata and ordinary application state.
- The desktop and terminal adapters may collect the reset confirmation phrase, but the core independently verifies it.
- A locked manager cannot read or mutate secrets.
- Vault and KeePass remain separate external credential providers and are not replaced by this local store.

## Validation

- Lifecycle state transitions.
- Existing-store overwrite prevention.
- Locked access rejection.
- Missing-key fail-closed behavior.
- Explicit reset confirmation and key/file deletion.
