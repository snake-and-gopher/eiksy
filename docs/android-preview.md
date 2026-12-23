# Eiksy Android preview

This branch contains a separate experimental client for Android 9 (API 28) and newer. It uses a native Java SSH transport (JSch) and the same xterm.js packages as the desktop frontend. The APK contains no ABI-specific native libraries. It does not yet use the Rust workspace or desktop vault.

## Install

Open the **Android preview** run in GitHub Actions, download the **eiksy-android-preview** artifact, extract the ZIP and install the APK on a test device. You can also use `adb install eiksy-android-preview.apk`. The package ID is `com.snakeandgopher.eiksy.preview`. Each fresh CI run generates a temporary signing key. Android requires uninstalling a differently signed preview first, which removes the stored host fingerprints. Use a disposable test account.

## Try it

1. Enter a reachable SSH host, port and username. Select password or choose a private key using the Android document picker (64 KiB maximum). Enter a passphrase for an encrypted key. Check the displayed SHA-256 host fingerprint against a trusted source. A changed key is rejected. To forget pins, clear the preview's application data only after verifying the change.
2. Run `ls -lh` in Terminal. Tap Ctrl then C to interrupt a process. The extra key row also offers Esc, Tab and arrows.
3. Open SFTP to browse folders over the same SSH connection. This preview lists up to 1,000 entries per directory and does not transfer files.
4. In AI, enter an HTTPS OpenAI-compatible API base (including the version path), model and optional token. Use a model with function calling. Ask for a memory check and inspect the proposed command before approving it. The provider receives the question and tool schema. Output stays local. The only available commands are `uptime`, `free -h`, `df -h`, `uname -srm`, `ip addr show` and `ls -la`.
5. Close disconnects the session. Reselect keys and reenter credentials for each connection. The app saves accepted server fingerprints in private preferences. It has no saved profiles, persistent vault, automatic approvals, background service, port forwarding, jump hosts or Kerberos.

## Build on Linux

Use Java 21, Node 22, zip, unzip, curl and Android SDK platform 35 with build-tools 35.0.0. Set `ANDROID_HOME` to the SDK directory.

```sh
npm ci --prefix frontend
android/build.sh
```

The script checks Maven dependency hashes and verifies the APK signature and alignment. The signed preview and local development key are in the ignored `android/build/` directory. Never use this signing key for production.
