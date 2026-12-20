# AI architecture

Core owns provider configuration, bounded OpenAI-compatible requests, conversation history, tool validation, pending approvals and execution. Chat has no tools. Local agent commands target the process's local machine; desktop session agent commands target the selected SSH profile. Provider traffic is restricted to loopback HTTP(S) or explicitly consented HTTPS remote endpoints; redirects are prohibited. Credentials remain in encrypted storage.

One typed command proposal may be returned per request. Commands use a simple executable and literal arguments; shell syntax and direct privilege launchers are rejected. Allow once, always for the exact operation during this chat, or deny. The operation and SSH route are bound to the pending approval; stale approvals cannot execute again. Locking storage and starting a new chat clear authorizations.

Results are bounded and remain local. A user can review output and submit sanitized facts as the next prompt. Audit stores an operation fingerprint and outcome rather than raw commands or output. Encrypted history is scoped to chat, local host or SSH profile.

Local Linux execution sets no-new-privileges and uses a bounded process timeout. Windows/macOS local execution is fail-closed pending a restricted-process implementation. The current provider adapter requires a running OpenAI-compatible model server; it does not download or embed model weights. See release acceptance for outstanding parity gaps.
