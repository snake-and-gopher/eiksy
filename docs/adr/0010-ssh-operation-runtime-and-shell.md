# ADR-0010: SSH operation runtime and interactive shell worker

- Status: Accepted
- Date: 2026-12-13

## Context

The native SSH transport is blocking. Calling it on the TUI event loop would freeze input and rendering. An interactive terminal also needs a long-lived SSH channel, streaming input/output, terminal resize, and a way to close the channel without leaking transport resources.

## Decision

Use standard-library worker threads and message channels for the first Rust operation runtime. Do not introduce an async runtime solely to wrap the current blocking libssh2 transport.

- Generic background operations receive a cooperative cancellation token and report lifecycle events.
- Workers must use finite I/O timeouts and check cancellation between blocking calls.
- Dropping an operation handle requests cancellation and detaches rather than blocking the UI destructor.
- Interactive SSH shell channels are owned by a dedicated worker thread in core.
- UI adapters send bounded-size input chunks, resize requests and close commands; they receive output bytes and non-sensitive lifecycle events.
- The shell worker switches the libssh2 session to non-blocking mode after channel setup so it can poll commands while reading terminal output.
- Credentials, raw libssh2 errors and transport internals are not exposed through shell events.

## Consequences

This keeps terminal and desktop adapters independent of the SSH implementation. The worker is a first transport milestone, not yet a complete TUI terminal experience. The adapter must still own local terminal mode, keyboard mapping, output rendering and restoration.

Cancellation is cooperative, not a claim that an arbitrary blocking system call can be forcibly interrupted. Connection establishment remains bounded by the transport's connect and I/O timeouts.
