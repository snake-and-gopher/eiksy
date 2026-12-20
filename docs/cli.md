# Native CLI

`eiksy-cli` opens a local-only AI conversation. `/provider` sets the OpenAI-compatible URL, model and optional masked token. A master password is required for storage. `/audit` shows redacted operation outcomes; `/new` clears the current conversation; `/lock` locks credentials and clears in-memory authorizations; `/quit` exits.

A proposed command requires allow once, always for this exact command in the current chat, or deny. Linux uses a direct process executor with no-new-privileges; Windows/macOS local execution currently rejects operations.

`eiksy-cli --sessions` opens the ratatui/crossterm SSH/SFTP workspace. It supports profile editing, host-key approval, secure storage, history, remote shell and SFTP runtime session switching.
