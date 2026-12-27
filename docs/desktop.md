# Desktop guide

[Back to Eiksy](../README.md)

## Desktop sessions

Double-click a profile in **Sessions** to open Terminal, SFTP and AI in one tab. Use the session AI tab for approved operations on that host. The sidebar AI tab opens independent chat. Unlock the vault and use the AI gear to configure the provider and model.

### SSH keys

Imported profiles with an explicit `IdentityFile` use **Private key** unless GSSAPI or a manual override takes precedence. Use absolute paths or `~/`. The key stays on disk. Save an encrypted key’s passphrase under **Authentication**. If file authentication fails, Eiksy can try agent identities unless `IdentitiesOnly yes` is set. In that mode provide a readable private key on disk.

### Port forwarding

With a session open, use the Sessions gear to start local TCP forwarding or a dynamic SOCKS5 CONNECT proxy on 127.0.0.1. Rules last only for the session. Each forwarded connection opens a new SSH transport using the profile.

## Desktop databases

Unlock the vault, open **DB**, then press **+** to save a PostgreSQL, MySQL or MongoDB connection. Enter a trusted URI including the database name, such as `postgresql://user:password@host/db`, `mysql://user:password@host/db` or `mongodb://user:password@host/db`. Percent-encode credentials. The TLS checkbox defaults to verified TLS and controls transport even when a URI specifies a different mode. Disable it only for trusted local connections. Profiles and URIs are encrypted in the vault. Editing requires re-entering the URI. Locking the vault closes database tabs.

### SSH jump hosts

Select an optional **SSH jump host** from Sessions. Verify its host key in Sessions first. Each database operation starts a temporary loopback tunnel using the SSH profile and its configured jump chain. No terminal needs to stay open. Use a single TCP host in the URI, reachable from the SSH server. MongoDB runs in direct mode, without SRV or replica discovery. PostgreSQL TLS checks the original database hostname. For MySQL and MongoDB over SSH the driver checks the certificate against 127.0.0.1. Disabling database TLS leaves traffic between the SSH host and database unencrypted.

### Run a query

Select a profile to open its **Execute** and **AI** tabs. The tree loads on open. **Reload tree** lists visible SQL columns by schema and table, or collections in the MongoDB database. In **Execute**, select an object to replace the editor contents with a preview query. **Run** shows the exact request for confirmation. SQL statements and MongoDB Extended JSON commands run with your account privileges, including writes and DDL. Each run opens a new connection. Keep transactions in a single run. Closing the window does not cancel work. Reload the tree after schema changes.

For MongoDB, run one command at a time. Each line below is a separate example.

```json
{"insert":"orders","documents":[{"id":1,"status":"open"}]}
{"find":"orders","filter":{"id":1}}
{"update":"orders","updates":[{"q":{"id":1},"u":{"$set":{"status":"paid"}}}]}
{"delete":"orders","deletes":[{"q":{"id":1},"limit":1}]}
```

Results show up to 500 rows or 4 MiB per result set. MongoDB cursor output shows the first batch. Use filters, projections and pagination for larger results.

### AI query builder and analysis

Use **AI query builder** in **Execute** to describe a read-only query. Optionally select a table in Tree for schema context. Review the data before sending, then insert or discard the suggestion. Only **Run** executes the query after confirmation.

Unlock the vault and configure AI to use **Draft query** or **Analyze**. Drafting shares the selected object's name and columns. Analysis shares up to 20 rows of the last result set. Both show the question and context before sending to the configured provider (32 KiB context limit). Review for sensitive data. Database AI has no execution tools or chat history. Treat every suggestion as untrusted and check it before running.
