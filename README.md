# Velux Control — Android Rust app v0.3.0

## v0.3.0
- Redesigned translucent rounded tiles and curtain illustration.
- Added basic tile reordering for the two initial blind cards.
- Added a floating rounded bottom navigation bar.
- Added background GitHub Releases check at startup and a manual check in Settings.
- The update checker displays the latest release link; installation still requires the user's approval.

## Important limitations
- Blind open/close/stop and position commands are still not wired to ESPHome.
- The current screen still uses the two initial blind cards; fully dynamic device and group tile models, group membership, and persistent visual ordering are not complete.
- USB firmware setup and Samsung Modes and Routines are not implemented.
- This is a prototype. Do not treat displayed slider positions as live device feedback.

## Build and releases
A push to main runs the GitHub Actions Android build and publishes a release if the build succeeds. The APK is ARM64 and debug-signed for testing.
