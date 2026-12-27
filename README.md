<p align="center">
  <img src="frontend/public/logo.png" alt="Eiksy" width="320">
</p>

# Eiksy — Think. Connect. Operate.

Eiksy is a Rust-native SSH/SFTP workspace with a desktop AI chat and explicitly approved session-agent operations. The terminal-first client and Tauri desktop share the same Rust application services. No legacy Go runtime or data migration is required.

![Eiksy Desktop showing an SSH terminal, SFTP browser, AI memory check and a SQL query sorted by service latency](docs/assets/eiksy-desktop.gif)

*This recording uses the desktop frontend with simulated SSH, SFTP and AI responses. The SQL demo runs against an in-memory SQLite fixture behind the PostgreSQL interface.*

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

## Desktop databases

Unlock the vault, open **DB**, then press **+** to save a PostgreSQL, MySQL or MongoDB connection. Enter a trusted URI including the database name, such as `postgresql://user:password@host/db`, `mysql://user:password@host/db` or `mongodb://user:password@host/db`. Percent-encode credentials. The TLS checkbox defaults to verified TLS and controls transport even when a URI specifies a different mode. Disable it only for trusted local connections. Profiles and URIs are encrypted in the vault. Editing requires re-entering the URI. Locking the vault closes database tabs.

Select an optional **SSH jump host** from Sessions. Verify its host key in Sessions first. Each database operation starts a temporary loopback tunnel using the SSH profile and its configured jump chain. No terminal needs to stay open. Use a single TCP host in the URI, reachable from the SSH server. MongoDB runs in direct mode, without SRV or replica discovery. PostgreSQL TLS checks the original database hostname. For MySQL and MongoDB over SSH the driver checks the certificate against 127.0.0.1. Disabling database TLS leaves traffic between the SSH host and database unencrypted.

Select a profile to open its **Execute** and **AI** tabs. The tree loads on open. **Reload tree** lists visible SQL columns by schema and table, or collections in the MongoDB database. In **Execute**, select an object to replace the editor contents with a preview query. **Run** shows the exact request for confirmation. SQL statements and MongoDB Extended JSON commands run with your account privileges, including writes and DDL. Each run opens a new connection. Keep transactions in a single run. Closing the window does not cancel work. Reload the tree after schema changes.

For MongoDB, run one command at a time, for example:

```json
{"insert":"orders","documents":[{"id":1,"status":"open"}]}
{"find":"orders","filter":{"id":1}}
{"update":"orders","updates":[{"q":{"id":1},"u":{"$set":{"status":"paid"}}}]}
{"delete":"orders","deletes":[{"q":{"id":1},"limit":1}]}
```

Results show up to 500 rows or 4 MiB per result set. MongoDB cursor output shows the first batch. Use filters, projections and pagination for larger results.

Use **AI query builder** in **Execute** to describe a read-only query. Optionally select a table in Tree for schema context. Review the data before sending, then insert or discard the suggestion. Only **Run** executes the query after confirmation.

Unlock the vault and configure AI to use **Draft query** or **Analyze**. Drafting shares the selected object's name and columns. Analysis shares up to 20 rows of the last result set. Both show the question and context before sending to the configured provider (32 KiB context limit). Review for sensitive data. Database AI has no execution tools or chat history. Treat every suggestion as untrusted and check it before running.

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
