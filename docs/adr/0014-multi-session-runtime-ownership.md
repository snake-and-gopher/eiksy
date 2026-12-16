# ADR-0014: Multi-session runtime ownership and attachment

## Status

Accepted.

## Context

The Rust TUI can create SSH shell and SFTP sessions and records their lifecycle,
but the current adapters own the live resources for the duration of an attached
screen. Leaving an SSH terminal closes its shell worker; leaving the SFTP browser
drops its connection. The runtime-session registry stores metadata only.

This is sufficient for reconnecting one session at a time, but it is not a
multi-session runtime. Keeping several metadata records does not keep several
independent transports alive, and adding a session switcher to the current
adapters would either close sessions or move transport ownership into the UI.

The console and future Tauri interface must share the same session behavior.
The UI may attach to a session, detach from it, or switch focus, but it must not
own the underlying SSH/SFTP resources.

## Decision

### Ownership

- Introduce a core-owned runtime host (the implementation may name it
  `SessionRuntime` or `RuntimeSessionHost`) as the single owner of live
  session resources.
- The host owns each authenticated SSH connection, shell/SFTP worker, command
  channel, event stream, cancellation signal and worker join handle for the
  lifetime of that runtime session.
- The existing lifecycle metadata remains non-secret and process-local. It
  describes state; it does not contain sockets, SSH handles, terminal bytes or
  credentials.
- A runtime session has a stable ID independent of its profile ID. Multiple
  sessions may use the same profile, each with an independent transport and
  worker.
- Connection establishment and worker shutdown must not block the TUI event
  loop. The host reports typed lifecycle events and bounded, sanitized errors.

### SSH shell sessions

- Move the lifetime of the SSH shell worker under the core runtime host.
  The TUI terminal adapter becomes an attachable view over a host-owned shell,
  not the owner of the shell handle.
- At most one interactive terminal view may be attached to a given shell
  session at a time. Detaching restores the local terminal and leaves the
  remote shell session alive.
- Switching to another session detaches the current view and attaches the
  selected view. It does not implicitly close either remote session.
- While detached, remote output is retained only in a bounded buffer. If the
  buffer limit is reached, the runtime must report that output was truncated;
  it must never grow memory without bound or silently claim a complete replay.
- Input is accepted only from the currently attached view. A stale or detached
  view cannot send input to the remote shell.

### SFTP sessions

- Move SFTP connection and worker ownership out of the TUI browser and into
  the core runtime host.
- Expose typed, bounded SFTP requests and responses through a session handle;
  the browser renders directory entries and submits operations but does not
  own an SSH connection or SFTP client.
- At most one browser view may be attached to a given SFTP session at a time.
  Detaching the browser leaves the SFTP session alive and releases local
  terminal mode.
- File transfer limits, path validation, destination protections and sanitized
  error behavior remain enforced in core, regardless of the attached UI.

### Attachment and lifecycle semantics

- Separate the remote session lifecycle (connecting, connected, disconnected,
  closing/closed, failed) from the local view attachment state (detached or
  attached). Detaching a view is not a remote disconnect.
- Explicit close, remote EOF/failure, transport loss and application shutdown
  are distinct transitions. Closing a session cancels its worker, closes the
  transport and joins/cleans up owned resources.
- Reconnect creates a new transport for the same logical runtime-session ID
  only after the previous worker has fully stopped. A failed reconnect returns
  the session to a disconnected state and preserves a safe error for display.
- Deleting or editing a saved profile does not mutate an already established
  connection. Reconnect requires the referenced profile to still exist; if it
  does not, the session remains visible but cannot reconnect until the user
  closes it or restores a matching profile.
- Live sessions and attachment state are never persisted. Only existing
  non-secret profile metadata and bounded connection history remain persistent.

### UI boundary and concurrency

- The TUI owns the local terminal, focus, rendering and input routing only.
  Tauri will use the same core host through a different attachment adapter.
- The host is the authority for session IDs, lifecycle transitions, attachment
  exclusivity, cancellation and resource cleanup.
- Every queue, output buffer, transfer and retained event stream is bounded.
  Slow or detached consumers must not cause unbounded memory growth or stall
  unrelated sessions.
- One session's failure or slow I/O must not block or terminate other sessions.
- Do not introduce a generic plugin/session framework. Implement only the SSH
  shell and SFTP capabilities already in the product.

## Consequences

Several SSH shells and SFTP sessions can remain connected simultaneously while
the user attaches to one view at a time. Session switching becomes a local
attachment operation rather than a reconnect operation. Core becomes the
enforced owner of transports and workers, allowing the TUI and Tauri adapters
to share the same behavior.

The implementation must introduce explicit attach/detach contracts, bounded
output delivery, worker shutdown/join behavior and concurrency tests before
the UI exposes multi-session switching. This ADR does not promise persistence
of live sessions across application restarts or simultaneous views attached to
the same session.
