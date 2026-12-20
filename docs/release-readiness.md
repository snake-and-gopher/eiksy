# Release readiness

See [release acceptance](release-acceptance.md). The native workflow builds Linux and Windows Rust binaries with Tauri assets. Artifacts have one-day retention; tagged releases publish named binaries after workspace tests and builds pass. The dependency audit is a separate PR gate. Rust dependencies are resolved by Cargo; a verified lockfile should be committed before release.
