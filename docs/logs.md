# Logs (desktop experiment)

Choose **Sessions → +** and a log type, select a saved source in Sessions, or open **Logs** within an SSH tab and click **Load logs**. Load again for a new snapshot. The text and severity filters narrow the loaded events locally.

- **Syslog · SSH** uses an open session’s saved SSH profile, with a separate connection and normal host key verification. Select the last 32,000 bytes of `/var/log/syslog` or `/var/log/messages`, or the last 150 systemd journal entries. The journal has a 32 KiB output limit. The viewer never requests sudo. If the account cannot read a file, pick another source.
- **Local file** reads the final 1 MiB of a UTF-8 file on the device. For file sources the viewer shows up to 500 lines, last line first. A byte limit may cut the oldest line. Syslog priority codes determine severity when present. Otherwise the viewer infers a level from keywords.
- **ELK · Elasticsearch** connects directly to the Elasticsearch REST endpoint, not the Kibana UI. Use a verified HTTPS endpoint and a read-only API key scoped to the selected index. Paste only the encoded key. HTTP is supported on loopback for testing. The viewer sends a fixed search to one index or pattern, such as `logs-*`. Choose the time range and optionally match a phrase in `message`. Results require `@timestamp` and include up to 200 events (2 MiB total). The viewer reads ECS fields `host.name`, `service.name`, `log.level` and `message`.

## Live Tail and saved sources

**Live Tail** reloads an SSH or Elasticsearch snapshot 15 seconds after the previous read finishes. Each SSH read opens a separate connection. Local filters remain active. Selecting an event, changing the source parameters, a read error switching tabs or closing Logs stops polling. Clear the selection and click Live Tail to resume. Events can fall outside the snapshot between reads. This is a viewer, not a syslog receiver or archive.

Enter a unique source name and choose **Save source**. If you entered a key, **Save with API key** stores it in the encrypted vault, bound to the endpoint and index. Clear the key before saving to omit it. SSH sources reference a profile. Open its SSH session to enable loading. Select a saved source and click **Load logs**. To replace one, delete it and save the new configuration. Search phrases, local files and results are never saved by the viewer.

## Analyze selected events

Check events and choose **Review**. Selections survive local filters. Verify the provider and model, redact sensitive data in the editable excerpt (32 KiB maximum), and edit your question. Only **Send to Eiksy** sends the question and excerpt for analysis. The request has no tools or chat history. Your provider's retention policy applies. Closing a dialog discards the view but cannot recall an in-flight request.
