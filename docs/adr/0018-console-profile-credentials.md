# ADR-0018: Console profile authentication and automatic SSH config refresh

- Status: Implemented
- Date: 2026-12-20

## Context

The core supports password, private key, agent and Kerberos authentication,
but profile creation in the TUI previously defaulted to Agent with no way
to configure credentials. Every connection also initialized/unlocked a
secret store, even when it used only OS authentication.

## Decision

- Refresh the user's default SSH config once on every TUI launch, including
  when the workspace already exists. A missing file is normal. Bound config
  input to 4 MiB. Do not execute Include directives or shell commands.
- Config-imported profiles are marked as managed. Refresh their endpoint
  and imported options, preserving user-selected authentication, local
  metadata, secret references and history. Never override manually owned
  profiles or automatically retarget stored credentials to a changed
  host, username or port. Existing unmarked saved profiles are treated as
  manually owned; removed aliases are retained to avoid deleting saved data.
- The profile menu shows its ID and authentication method. C configures
  Agent, Password, Private key or Kerberos. E edits connection fields
  including a single ProxyJump alias, validated through the core route
  planner. Manually editing fields transfers management to the user.
- U explicitly initializes/unlocks or locks the shared OS-keyring-backed
  vault. The state is visible in the menu. Locking drops decrypted storage
  but does not disconnect previously authenticated SSH channels. The
  connection service resolves only the secrets required by its route.
- Use an echo-disabled password prompt. Read only the private-key file
  selected by the user (the imported IdentityFile path is merely a
  suggestion). Bound private-key reads to 1 MiB and hold credentials in
  zeroizing buffers. Store them only through the core application service.
- Allocate new opaque references for every credential change; write the
  encrypted records before atomically publishing the metadata. Never
  overwrite the previous credentials in place. Retain superseded or
  unreferenced encrypted records until an explicit safe cleanup workflow
  is implemented. A failed metadata commit cannot invalidate the previous
  profile's secrets.

The vault unlock mechanism in this increment is the existing OS credential
store, not a separate user master-password implementation. No secret values
are included in profile metadata, diagnostics, or startup import.

## Acceptance

Core tests cover credential persistence and resolution, locked-storage
rejection, GSSAPI without a vault, and automatic config merge conflicts.
The TUI startup and profile menu use the same core authentication service.

