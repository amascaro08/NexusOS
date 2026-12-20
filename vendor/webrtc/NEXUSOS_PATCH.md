# NexusOS patch to webrtc-rs

Base: crates.io `webrtc` 0.21.2, crate checksum
`bfaa0dbffad326ea458bf767f4e9c33381c669b2e8ebeda5b03fd1e9e7eb22b1`.
Source and licences: <https://github.com/webrtc-rs/webrtc>, MIT OR Apache-2.0.
Examples, tests, docs and the crate's own Cargo.lock were left out; the manifest's
example targets were removed with them.

NexusOS changes, all in the receive path:

- `DRIVER_TO_TRACK_REMOTE_EVENT_CHANNEL_CAPACITY` is 4096 instead of 256
  (`src/peer_connection/driver.rs`). On a ROG Ally after a Wi-Fi pause the socket held
  a backlog that the driver handed over faster than the track reader on the same
  thread could take it, and the 256-packet queue dropped packets that had arrived.
- Those drops are counted in `webrtc::nexus::TRACK_PACKETS_DISCARDED` (`src/lib.rs`)
  and logged at powers of two instead of once per packet.
