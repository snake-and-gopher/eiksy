# Eiksy — Think. Connect. Operate.

Eiksy is a Rust-native SSH/SFTP workspace with a desktop AI chat and explicitly approved session-agent operations. The terminal-first client and Tauri desktop share the same Rust application services. No legacy Go runtime or data migration is required.

![Eiksy Desktop connecting over SSH, browsing files via SFTP and approving a memory check in the session agent](docs/assets/eiksy-desktop.gif)

*The demo uses a scripted local AI provider. Eiksy runs the approved `free -h` command on a live test SSH server.*

## Run

- [Android preview](docs/android-preview.md) — experimental standalone SSH client for Android 9 and newer.
- **Desktop:** `eiksy-desktop` (release artifact: `eiksy-<platform>`).
- **Local AI conversation:** `eiksy-cli`. It does not create SSH sessions.
- **SSH/SFTP console:** `eiksy-cli --sessions`.
- `eiksy-cli --help` and `--version` do not access credentials.

The workspace imports supported aliases from `~/.ssh/config` at startup. Protect secrets with a master password and your operating system credential store. Only one application process may write the shared workspace at a time. Host keys must be explicitly trusted on first use; changed keys are rejected.

## Desktop sessions

Double-click a profile in **Sessions** to open Terminal, SFTP and AI in one tab. Use the session AI tab for approved operations on that host. The sidebar AI tab opens independent chat. Unlock the vault and use the AI gear to configure the provider and model.

Imported profiles with an explicit `IdentityFile` use **Private key** unless GSSAPI or a manual override takes precedence. Use absolute paths or `~/`. The key stays on disk. Save an encrypted key’s passphrase under **Authentication**. If file authentication fails, Eiksy can try agent identities unless `IdentitiesOnly yes` is set. In that mode provide a readable private key on disk.

With a session open, use the Sessions gear to start local TCP forwarding or a dynamic SOCKS5 CONNECT proxy on 127.0.0.1. Rules last only for the session. Each forwarded connection opens a new SSH transport using the profile.

## Build and test

Install stable Rust, Node.js 22, and platform prerequisites for Tauri. On Debian/Ubuntu install:

    sudo apt-get install pkg-config libdbus-1-dev libkrb5-dev libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev

Build the webview assets and native binaries:

    npm ci --prefix frontend
    npm run build --prefix frontend
    cargo fmt --all -- --check
    cargo test --workspace
    cargo build --release -p eiksy-desktop -p eiksy-cli

Cargo builds embed `frontend/dist` by default. Rebuild the frontend before compiling the desktop app. For live development, run `npm run dev --prefix frontend -- --host 127.0.0.1 --port 1420 --strictPort` and `cargo run -p eiksy-desktop --no-default-features` in separate terminals.

Windows requires MSVC and the WebView2 runtime. SSH Kerberos uses native Linux GSSAPI and Windows SSPI. macOS Kerberos is not supported.

## Capabilities and acceptance status

- Saved SSH profiles, key/password/agent/GSSAPI authentication, ProxyJump, pinned host keys, multiple SSH terminal and SFTP sessions.
- Password-wrapped encrypted storage, OS keyring, explicit lock/unlock.
- OpenAI-compatible loopback or explicitly enabled HTTPS provider. Desktop chat is separate from session agents; CLI AI operates on the local host only.
- Typed command proposals, per-session diagnostic presets and one-time approvals, bounded outputs, redacted audit hashes and encrypted conversation history. Raw command results are not automatically sent to the model.
- Linux local commands run without a shell or additional privileges; other platforms currently reject local execution rather than silently weaken security.

See [Rust runtime](docs/rust-runtime.md), [release acceptance](docs/release-acceptance.md), [AI](docs/ai.md), [CLI](docs/cli.md), and [security](SECURITY.md). The acceptance checklist is authoritative; do not treat a successful build alone as proof of complete product parity.

## Support

See [support](SUPPORT.md).

## License

Apache-2.0.
