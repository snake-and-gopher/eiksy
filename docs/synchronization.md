# Sync SSH profiles between Desktop and Android

Unlock the desktop vault and choose **Sync** in the sidebar. On Android open **Settings → Sync**. The archive contains IDs, names, hosts, ports, usernames, favorites and folder paths. Configure authentication and jump hosts separately before connecting. Keys, passwords, host trust, forwarding rules, AI permissions, chats, databases and logs stay local.

## Transfer once

Enter a unique passphrase of at least 12 characters and choose **Export .eiksy**. Desktop writes to Downloads. Android opens the system file picker. Transfer the file, enter the same passphrase on the other device and choose **Import .eiksy**. Review the changes before applying. Keep the passphrase separately. Losing it makes the archive unreadable.

## Keep devices in sync

1. Create a folder on an HTTPS WebDAV server. Enter a direct file URL ending in `.eiksy`, a username and an app password distinct from the archive passphrase.
2. Choose **Test** to verify an existing archive. For a new file, verify the folder yourself. Both a missing folder and a missing file may return HTTP 404.
3. Choose an interval, **Save**, then **Sync now**. Review the first transfer on each device. Save stores credentials, passphrase and sync history in encrypted local storage. **Forget** clears this state and leaves the remote file intact.
4. Scheduled checks run while the app is visible and unlocked after a successful sync with saved settings. Automatic sync can add profiles. Only grant write access to trusted devices.

The server must honor conditional PUT requests and provide strong ETags for updates. Redirects are disabled. If another client updates the file during sync, retry to review the latest changes.

Profiles match by ID. Independent profiles with the same address can appear twice. Concurrent edits require manual review. A different host, username or port under the same ID blocks sync to protect local credentials. Use a new profile for a changed endpoint. Deleting a profile locally leaves remote copies intact. Importing an archive or resetting sync history can restore deleted entries.

Version 1 uses Argon2id (32 MiB, three passes, one lane) and AES-256-GCM with a fresh salt and nonce. Limits are 2,000 profiles and 700,000 bytes of normalized directory JSON.
