# Eiksy Android preview

Eiksy includes an experimental client for Android 9 (API 28) and newer. It uses a native Java SSH transport (JSch) and the same xterm.js packages as the desktop frontend. The APK contains no ABI-specific native libraries. It shares the SSH agent policy and prompts with desktop and uses Android Keystore for credentials.

## Install

Open the **Android preview** run in GitHub Actions, download the **eiksy-android-preview** artifact, extract the ZIP and install the APK on a test device. You can also use `adb install eiksy-android-preview.apk`. The package ID is `com.snakeandgopher.eiksy.preview`. Install subsequent previews over the existing app with `adb install -r eiksy-android-preview.apk`. Android requires the same signing certificate and a non-decreasing version code. Earlier CI previews through 0.8.3 used disposable keys. Before removing one, keep independent copies of credentials and connection details. Uninstalling removes saved profiles, keys, chats and host fingerprints.

### Configure preview signing once

A repository administrator runs `bash android/setup-preview-key.sh` from a trusted checkout with a JDK and authenticated GitHub CLI. It reuses the local preview key in `android/build/debug.jks` or creates one, then uploads it as the Actions secret `ANDROID_DEBUG_KEYSTORE_BASE64`. Back up the keystore securely outside the checkout. The debug password is public, so keep the file itself private. Do not commit it or use it for a production release. To restore a missing secret, put the original file back in that location before running the script.

Dispatch **Android preview** on a trusted branch after setup. The workflow installs a lower-version test build, saves a profile, upgrades in place and reconnects. Without the secret it only tests with a disposable key and skips APK publication. A malformed secret fails signing. Compare the SHA-256 certificate digest printed by `apksigner verify --print-certs` across builds. Local builds use the same identity only if they have the same keystore.

## Try it

1. Choose **New session** on the Sessions screen or tap **Edit** on a saved profile. Enter a reachable SSH host, port and username. Use **Check Connection** to verify SSH authentication without opening a shell. Use **Save Session** to store connection details. Enable **Remember password or passphrase** to keep the secret. Uncheck it and save to remove it. Saved credentials and AI tokens are encrypted using Android Keystore. Tap **Connect** in the Sessions list, which connects immediately with saved credentials. Otherwise enter credentials and tap **Continue**. Select password or choose a private key using the Android document picker (64 KiB maximum). Check the displayed file name and path (or provider URI). Enter a passphrase for an encrypted key. If login fails, correct the username or passphrase and retry without reselecting the file. Check the displayed SHA-256 host fingerprint against a trusted source. Settings can optionally trust new keys automatically. This skips first-use identity verification. A changed key is always rejected. To forget pins, clear the preview's application data only after verifying the change.
2. Run `ls -lh` in Terminal. Tap Ctrl then C to interrupt a process. The extra key row also offers Esc, Tab and arrows. Tap the terminal to open the keyboard. Hold a line to select it or tap **Select** to browse a frozen copy of the terminal history. Long-press a word and drag the selection handles, then tap **Copy**. **Done** returns to live output. Copying uses the system clipboard and can include secrets. Tap **Paste** to insert clipboard text without adding Enter. Text containing tabs or line breaks opens an editable preview before transmission. On the Sessions screen, open **Settings** and use the font controls to adjust text from 8 to 22 px (default 11). The app remembers this setting.
3. Open SFTP to browse folders over the same SSH connection. Filter names in the current folder. Use **Upload** to pick a phone document and confirm its remote name. **New text file** opens a draft, including empty files. Change its name if a file already exists. Uploads and new files use private permissions and require SFTP hard links on servers with POSIX rename, or standard non-overwriting SFTP rename elsewhere. Tap a file to download through the Android document picker or edit UTF-8 text up to 1 MiB. Save changes replaces the file with a temporary sibling using the OpenSSH POSIX rename extension. This requires directory write permission and matching owner and group. Ordinary mode bits are preserved. Extended attributes, ACLs and hard links may change. The browser lists up to 1,000 entries per directory.
4. In **AI**, enter `uptime`, `/run df -h` or `/help` directly without a provider. For natural-language tasks, save an HTTPS OpenAI-compatible chat endpoint, model and optional token in Settings. The model must follow JSON instructions. Under **Agent permissions**, enable filtered output sharing for follow-up steps. By default the agent stops after a command and keeps its results local. Preset diagnostics and service active states can return filtered output automatically. Other results require approval of a filtered preview before they enter the current task context. Cancel keeps the result local and stops the task. Direct commands stay local. Filtering is best-effort and host details may be disclosed. Follow-up questions include up to 12 prior exchanges (16,000 characters total) for the same profile, host, account, provider URL and model. This includes previous agent command names and arguments, questions and answers. Raw output and local requests are excluded. A model answer can mention information you previously shared. Clear chat to reset the conversation.
   - Use **Settings → Agent permissions → Tool permissions** to choose Ask every time, Auto for listed diagnostics, or Block. New installations start in Ask mode. Android remembers settings across profiles on this device. The desktop scopes them to an open session. Both use the same catalog in `crates/eiksy-core/src/agent/policy.tsv`. Unknown utilities are blocked. Other arguments require one-time approval. Review every argument. The agent runs with the SSH account's permissions. Shell syntax is rejected.
   - Each command runs in a separate exec channel. The chat records the command, duration and combined output (16 KiB limit). Stop interrupts local processing and closes the channel but cannot undo remote actions.
5. Close disconnects the session. Enable **Save encrypted private key** before saving a profile to keep a local encrypted copy (independent of the passphrase checkbox). Save again with that option cleared to remove the copy. Keep your original key safe because uninstalling removes the copy. The app saves accepted server fingerprints in private preferences. It has no port forwarding, jump hosts or Kerberos.

## Build on Linux

Use Java 21, Node 22, zip, unzip, curl and Android SDK platform 35 with build-tools 35.0.0. Set `ANDROID_HOME` to the SDK directory.

```sh
npm ci --prefix frontend
android/build.sh
```

The script checks Maven dependency hashes and verifies the APK signature and alignment. The signed preview and local development key are in the ignored `android/build/` directory. Never use this signing key for production.

## Session switching and background work

Sessions and Settings are separate bottom tabs. Open a saved profile to start one connection per profile. Use the top strip to switch servers or return to Sessions. Resume keeps the existing shell, SFTP view, editor and chat. Close disconnects only the selected session.

An Android foreground service maintains live sessions while the app is in the background. Allow notifications in Settings to see the session count. Force-stop, network loss, process termination and device reboot can still end SSH connections. Use a remote terminal multiplexer for long-running commands.

Chat history, including local command output, is encrypted per profile on this device. Reconnecting restores the latest 100 entries within a 120,000-character storage budget. Clear chat or delete the profile to remove the history. History is sent only when you ask the model a new question.

## Share terminal output

Use **Attach terminal text** inside a session chat to inspect recent commands. Prompt detection is approximate and limited to the retained terminal buffer. Multiple selections include complete displayed outputs in execution order. With one command choose **Full output** or **Choose lines**. Review and edit before sending. Command blocks are unmasked, so remove any secrets. The manual fallback uses selected text or visible rows. An attached question is analysis only. Only the question and answer are saved in chat. The answer may quote the excerpt.

### Branding

The Android build uses the [shared light and dark artwork](../frontend/public/brand) from the checked-out GitHub revision. Changes to these assets on main trigger a preview build. Install the new APK to refresh the artwork. The app needs no GitHub access at runtime.

### Version numbers

Starting with the next release after v0.1.14, Android, desktop and CLI display the release tag without its leading `v`. The published v0.1.14 APK still reports `0.8.5-preview`.

Pull requests build all three clients in the same GitHub Actions workflow. Run 428 produces `0.0.0-ci.428`. Standalone preview builds use their own workflow run number. Reruns keep the same display version. Local Android builds default to `0.0.0-local`.

Android uses a separate numeric `versionCode` based on build time in seconds since 2020 UTC. This keeps new APKs installable over the old preview (code 16) even when the displayed version decreases. The signing certificate must also match.


## File requests in AI

Ask for a concrete action and an absolute path, for example `Create /tmp/notes.txt containing the deployment checklist` or `Replace port=80 with port=8080 in /tmp/demo.conf`. Open the proposed draft and review it before saving. An edit applies only if the literal text matches exactly once. The original remains available for comparison. The agent can also suggest opening a remote file or transferring it. The Android document picker controls access to local files.

Opening a file in the editor does not send its contents to the provider. Choose **Attach to AI** for selected text or the entire document (up to 64,000 characters). Check the preview for secrets before sending. This is a single analysis request without tools. Model responses may include shared text and are retained in chat history.
