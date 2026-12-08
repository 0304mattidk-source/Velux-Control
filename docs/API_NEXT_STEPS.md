# ESPHome API next steps

The Native API is a protobuf-based TCP protocol, normally on port 6053.

1. Send `ListEntitiesRequest` after connection.
2. Parse `ListEntitiesCoverResponse`, retain each cover's key and support flags.
3. Send `SubscribeStatesRequest`.
4. Parse `CoverStateResponse` to update actual positions.
5. Send `CoverCommandRequest` with position or stop fields for Open/Close/Stop/Set Position.
6. Validate generated message wrappers and sender APIs against the pinned crate version before claiming working control.

The user's current firmware has `api: reboot_timeout: 0s` and no API encryption key configured, so the first connection is expected to use plaintext. The Home IO Control `io_system_key` is separate from the ESPHome API encryption key and must never be logged.
