# Velux Control — Android Rust app v0.4

## Changes in v0.4
- Pinned the ESPHome Rust client dependency to the documented `esphome-native-api` 3.0.0 release.
- Corrected the connection code to use `EspHomeApi::start`, `Connection::receiver`, and Tokio broadcast receiver semantics.
- Added handling for receiver lag and closed connections.
- Fixed Tokio runtime builder qualification.

## Current functionality
- Android UI with vertical blind sliders and four navigation sections.
- Local blind/group data model.
- A settings screen to enter the ESP32 IP and test the ESPHome Native API connection.
- A real TCP + ESPHome protocol handshake attempt on port 6053.

## Not implemented yet
- Entity listing and automatic cover discovery.
- Cover open/close/stop/set-position commands.
- Live position feedback.
- Dynamic cards and full group member management.
- USB setup/firmware flashing and Samsung Modes and Routines.
- No APK has been built and the code has not been compiled or tested against the user's live ESP32.

## Automatic Android APK and GitHub Releases

The repository includes `.github/workflows/android-release.yml`.

- A push of a tag beginning with `v` (for example `v0.4.1`) starts an Android release build.
- GitHub Actions builds an ARM64 Android APK (debug-signed, suitable for testing/sideloading) and creates a GitHub Release containing `Velux-Control.apk` and `Velux-Control-source.zip`.
- You can also start a build manually from the repository's **Actions** tab using **Run workflow**. A manual run uploads the files as a workflow artifact but does not publish a Release.

To publish a release after pushing the project to GitHub:

```sh
git tag v0.4.1
git push origin v0.4.1
```

The first workflow run is also the first real compilation check. If the existing Rust code or Android toolchain has a build error, the Actions log will show it; this project has not yet been compiled successfully in this development environment. The APK is currently debug-signed for testing. Before distributing updates as a long-term app, we should configure one persistent signing key in GitHub Secrets so Android accepts each new version as an update.

## Build locally
```sh
cargo run --bin velux-control-preview
```
For Android, install Android SDK, NDK, Java, and Rust:
```sh
rustup target add aarch64-linux-android
cargo install cargo-apk2
cargo apk2 build --target aarch64-linux-android --lib --release
```
Slint Android guide: https://docs.slint.dev/latest/docs/slint/guide/platforms/mobile/android/

## Safety
The app does not flash firmware or alter pairing. Firmware updates must preserve the ESPHome node ID and system key.
