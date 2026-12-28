# Logs (desktop experiment)

Open **Logs** in the sidebar. Choose a source and click **Load logs**. Load again for a new snapshot. The text and severity filters narrow the loaded events locally.

- **Syslog · SSH** uses an open session’s saved SSH profile, with a separate connection and normal host key verification. Select the last 32,000 bytes of `/var/log/syslog` or `/var/log/messages`, or the last 150 systemd journal entries. The journal has a 32 KiB output limit. The viewer never requests sudo. If the account cannot read a file, pick another source.
- **Local file** reads the final 1 MiB of a UTF-8 file on the device. For file sources the viewer shows up to 500 lines, last line first. A byte limit may cut the oldest line. Syslog priority codes determine severity when present. Otherwise the viewer infers a level from keywords.
- **ELK · Elasticsearch** connects directly to the Elasticsearch REST endpoint, not the Kibana UI. Use a verified HTTPS endpoint and a read-only API key scoped to the selected index. Paste only the encoded key. HTTP is supported on loopback for testing. The viewer sends a fixed search to one index or pattern, such as `logs-*`. Choose the time range and optionally match a phrase in `message`. Results require `@timestamp` and include up to 200 events (2 MiB total). The viewer reads ECS fields `host.name`, `service.name`, `log.level` and `message`.

The viewer does not persist keys or logs, and never shares them with AI. Closing the dialog discards the results. In-flight reads can finish in the background. This experiment does not run a syslog listener or ingest events.
