# Rust runtime

The application has one Rust backend and two presentation adapters:

- `eiksy-core`: workspace ownership, encrypted credential storage, OpenSSH profile import, SSH/SFTP/Kerberos transports, runtime shell/SFTP workers, AI provider and command approval service.
- `eiksy-tui`: terminal presentation, console session management and local agent conversation.
- `eiksy-cli`: native entry point.
- `eiksy-desktop`: Tauri IPC adapter with local Vite/xterm webview.
- `eiksy-gssapi-spike`: native Linux GSSAPI and Windows SSPI implementation used by the runtime.

The workspace has a process-level advisory lock, atomic metadata writes, and bounded encrypted records. No previous Go/Wails state is imported. Existing Rust keyring records with a raw data-encryption key are upgraded to a password-encrypted key after a successful vault unlock. The password is used for Argon2 key derivation and cleared after unlock; the independently random data-encryption key is wrapped with XChaCha20-Poly1305 in the OS keyring.

AI provider configuration and token are one encrypted record. Conversation history contains user and model messages plus redacted audit metadata and is encrypted. Pending approvals and raw execution results never persist or resume automatically. Desktop remote commands use a separate authenticated connection to the approved profile and revalidate its entire jump route; they do not inject text into the interactive terminal.

## Acceptance

See [the explicit acceptance checklist](release-acceptance.md). Historical ADRs describe the preceding architecture and remain as decision history, not current build instructions.
