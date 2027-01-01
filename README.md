<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="frontend/public/brand/logo-dark.svg">
    <img src="frontend/public/brand/logo-light.svg" alt="Eiksy" width="360">
  </picture>
</p>

<h1 align="center">SSH, files, databases and logs in one workspace</h1>

<p align="center">
  Open a terminal, browse remote files and ask an AI agent to investigate the host you're connected to.<br>
  Use your existing SSH config. Bring your own AI provider or leave AI off.
</p>

<p align="center">
  <a href="https://github.com/snake-and-gopher/eiksy/releases/latest"><strong>Download for Linux or Windows</strong></a> ·
  <a href="docs/android-preview.md"><strong>Android</strong></a> ·
  <a href="docs/cli.md">CLI guide</a> ·
  <a href="#build-from-source">Build from source</a>
</p>

![Eiksy Desktop opens an SSH terminal, browses files over SFTP, checks memory with AI, runs a SQL query and reviews two Elasticsearch events with Eiksy](docs/assets/eiksy-desktop.gif)

<details>
<summary>About this 35-second demo</summary>

The recording shows the current desktop interface with simulated SSH, SFTP, Elasticsearch and AI responses. The SQL query runs against an in-memory SQLite fixture behind the PostgreSQL interface. The final scene shows [Live Tail](docs/logs.md) and how to review selected events before sending them to AI.

</details>

## Investigate a slow service

1. **Find the host.** Search by alias, user, address or port. Double-click a profile to open **Terminal**, **SFTP**, **Logs** and **AI** together. Star frequently used hosts to keep them at the top.
2. **Check the server.** Run `uptime` yourself or ask the session agent *“How much memory is available? Is the server using swap?”* If you've already run a command, select the lines you want to share.
3. **Inspect the files.** Switch to **SFTP** to browse the same host's directory tree and download a log. Keep the terminal open while you work.
4. **Check the data.** Open a database in **Sessions**, select a table and review the generated preview query. Run it or edit it first. For a private database, reuse a saved SSH profile as a jump host.
5. **Review the logs.** Open a saved Elasticsearch source alongside the database, select relevant events and review the excerpt before sending it to Eiksy.

[Desktop guide](docs/desktop.md) · [ELK and syslog (experimental)](docs/logs.md) · [Database connections and TLS](docs/desktop.md#desktop-databases) · [AI permissions](docs/ai.md)

## Get started

The demo shows the development version. The [latest published release](https://github.com/snake-and-gopher/eiksy/releases/latest) predates some of these features. For the full desktop workflow shown above, [build from source](#build-from-source).

| Platform | What to download | First step |
| --- | --- | --- |
| Linux x64 | [Desktop](https://github.com/snake-and-gopher/eiksy/releases/latest/download/eiksy-linux-amd64) · [CLI](https://github.com/snake-and-gopher/eiksy/releases/latest/download/eiksy-cli-linux-amd64) | Make the downloaded file executable with `chmod +x` and launch it. |
| Windows x64 | [Desktop](https://github.com/snake-and-gopher/eiksy/releases/latest/download/eiksy-windows-amd64.exe) · [CLI](https://github.com/snake-and-gopher/eiksy/releases/latest/download/eiksy-cli-windows-amd64.exe) | Run the executable. Desktop requires WebView2. |
| Android 9+ | [APK](https://github.com/snake-and-gopher/eiksy/releases/latest/download/eiksy-android.apk) | [Installation and updates](docs/android-preview.md) |

### Your first desktop connection

Eiksy imports supported aliases from `~/.ssh/config` at startup. Choose an imported profile or click **+** in **Sessions** to add a host. Double-click the profile and verify its fingerprint before trusting it. Eiksy rejects changed host keys.

### On Android

Choose **New session**, enter your SSH details, then use **Check Connection** and **Save Session**. Tap **Connect** in the list. Switch between active sessions, edit remote text files over SFTP and chat with the session agent. The database explorer is desktop-only.

### In a terminal

Run `eiksy-cli --sessions` for SSH and SFTP. Run `eiksy-cli` for local AI chat. The local agent can execute commands on Linux only. [CLI reference](docs/cli.md)

## Choose what AI can do

Unlock the desktop vault and open **AI settings** to configure an OpenAI-compatible provider on localhost or explicitly enable a remote HTTPS endpoint.

| Where you ask | What happens |
| --- | --- |
| **AI** in the sidebar | Chat without giving the model any tools. |
| **AI** in an SSH session | The agent can run diagnostics on that host. Use **Tool permissions** to allow eligible checks, require approval or block a utility. |
| **AI query builder** in a database session | Review the schema context before sharing it. Inspect the suggested query in the editor and confirm execution yourself. |

Raw command output stays local by default. You can share selected terminal lines or enable filtered diagnostics. Review excerpts for secrets before sending them to your provider.

## Connections and credentials

[Sync SSH profiles between Desktop and Android](docs/synchronization.md) using encrypted files or HTTPS WebDAV.

- **SSH** supports passwords, private keys, SSH agents, ProxyJump and Kerberos on Linux and Windows. Use local TCP forwarding or a SOCKS5 proxy for the lifetime of a session.
- **PostgreSQL, MySQL and MongoDB** support direct connections and SSH tunnels. Use a read-only database account for exploration. Confirmed queries run with your account's privileges.
- **Desktop vault** protects credentials with a master password and the OS credential store. Only one process can write to the shared workspace at a time.

[Security policy](SECURITY.md) · [Release checklist](docs/release-acceptance.md) · [Architecture](docs/architecture.md)

## Build from source

Install stable Rust, Node.js 22 and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform. Windows builds require MSVC and WebView2.

<details>
<summary>Debian and Ubuntu dependencies</summary>

```sh
sudo apt-get install pkg-config libdbus-1-dev libkrb5-dev libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev
```

</details>

```sh
git clone https://github.com/snake-and-gopher/eiksy.git
cd eiksy
npm ci --prefix frontend
npm run build --prefix frontend
cargo build --release -p eiksy-desktop -p eiksy-cli
```

Launch `eiksy-desktop` or `eiksy-cli` from `target/release/`. Cargo embeds `frontend/dist`, so rebuild the frontend after changing the interface.

<details>
<summary>Development and tests</summary>

```sh
cargo fmt --all -- --check
cargo test --workspace
```

For live development, run `npm run dev --prefix frontend -- --host 127.0.0.1 --port 1420 --strictPort` and `cargo run -p eiksy-desktop --no-default-features` in separate terminals.

[Runtime notes](docs/rust-runtime.md) · [Build Android](docs/android-preview.md)

</details>

## Help shape Eiksy

[Report a bug or suggest a feature](https://github.com/snake-and-gopher/eiksy/issues) · [Support development](SUPPORT.md) · [Apache 2.0 license](LICENSE)
