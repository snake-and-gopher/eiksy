# Rust cutover acceptance

The Go/Wails runtime is removed in this cutover. This is not a claim of verified feature parity. The following gates must be met before declaring the new release production-ready.

- [ ] All Linux/Windows Rust workspace tests, frontend build, dependency audit and binary builds green.
- [ ] Linux live Kerberos integration green, real Windows Active Directory interoperability accepted.
- [ ] Manual Tauri run on Linux and Windows: profile CRUD, password/key/agent/Kerberos, jump hosts, session tabs, terminal resize, file upload/download, lock/unlock.
- [ ] AI request and end-to-end approve/deny/execute/continue accepted with a local and HTTPS provider.
- [ ] Native Windows restricted-token local-command executor (currently fail-closed); local file read/write/list tool parity.
- [ ] Embedded local model lifecycle and automatic model selection (currently external OpenAI-compatible model).
- [ ] External Vault/KeePass connectors; port forwarding and advanced command policy parity.
- [ ] Persistent always-approval policy, full local/remote diagnostics and remediation tools, debug-log viewer, global skill management UI.
- [ ] Complete console/desktop agent UX and cross-platform release acceptance, including workspace concurrency behavior and vault recovery.

No Go fallback. No bypass of a failed security boundary. The PR should remain a draft until outstanding release-critical items are resolved.
