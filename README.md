# Velux Control — Android Rust app v0.4.0

## v0.4.0
- Dynamic blind cards loaded from local configuration.
- Persistent blind and group data, including reordering.
- Group creation, deletion, member assignment, and group reordering.
- ESPHome Native API cover discovery, entity-key binding, open/close/stop and position commands.
- Reads the cover state response after a command when the ESPHome device reports it.
- Automatic update check at startup and manual update check in Settings.
- Lucide open-source SVG icons included under the ISC license.

## Setup
1. Make sure the ESP32 and phone are on the same Wi-Fi network.
2. Open Settings and enter the ESP32 IP address (the current Home IO Control node uses port 6053).
3. Tap Find gardiner på ESP32.
4. Type the name of the app tile to bind the discovered cover to, or leave it empty to create a tile using the cover's name.
5. Tap Tilknyt til valgt gardin.

The app uses ESPHome's Native API directly. It does not require Home Assistant to be running.

## Important limits
- A blind must be exposed as an ESPHome cover entity and bound in the app. A 1-way broadcast controller is not a native API cover and cannot provide 2-way position feedback.
- This build has not yet been tested against the user's live ESP32. Verify discovery and one command with the first paired 2-way MK08 before using it on additional blinds.
- USB firmware flashing/setup is not implemented. Do not reset or flash the existing ESP32 configuration as part of this app setup.
- Samsung Modes and Routines integration is not implemented.
- Update checking detects and links to a release; Android installation still requires user confirmation.
- The APK is ARM64 and debug-signed for testing. A persistent signing key is needed for seamless in-place upgrades.

## Build and releases
A push to main runs the GitHub Actions Android build and publishes a release if the build succeeds.
