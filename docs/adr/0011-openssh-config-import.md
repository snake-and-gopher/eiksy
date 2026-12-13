# ADR-0011: OpenSSH client configuration import

- Status: Accepted
- Date: 2026-12-13

## Context

Users commonly maintain SSH aliases in ~/.ssh/config. Importing the common connection fields avoids forcing them to recreate each profile manually while keeping credential values out of workspace state.

## Decision

Implement a pure parser in eiksy-core for the common Host, HostName, User, Port, IdentityFile, ProxyJump and GSSAPIAuthentication directives.

- Preserve concrete Host aliases as profile identities.
- Apply wildcard Host blocks to concrete aliases and honor negated patterns.
- Follow OpenSSH first-obtained-value behavior for scalar directives.
- Accumulate IdentityFile entries.
- Do not execute ProxyCommand, shell expansions or commands.
- Do not follow Include directives or evaluate Match blocks in this parser.
- Surface ProxyJump and GSSAPI settings as import metadata only; transport execution requires separate explicit support.
- The parser performs no file I/O. The caller owns path selection, size limits and user approval.

## Consequences

The parser is deterministic and unit-testable without touching user files. Imported identity paths are references only; private-key contents and passphrases must still be resolved through Rust secure storage. The initial parser is intentionally not a complete implementation of every OpenSSH configuration directive.
