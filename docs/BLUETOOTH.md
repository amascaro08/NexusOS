# Bluetooth management

Settings → Bluetooth uses the host's existing BlueZ D-Bus service. Refresh is explicit;
no periodic polling runs. Device names, object paths and battery values stay in memory,
not settings, reports or telemetry. Missing BlueZ, an off/blocked adapter, sandbox
restrictions or denied session permissions produce a failure rather than a fake device.

Discovery acquires one lease on the first powered adapter for at most fifteen seconds
of scanning; gaming interrupts that wait. Stop releases only NexusOS's lease, so a
system scanner can remain active. D-Bus operations have timeouts and run on the
maintenance worker, never on transport/decoder/render threads. Changing devices is
blocked during tracked local games and streaming.

Select an unpaired device in pairing mode to request no-PIN pairing. NexusOS registers
an agent for only that connection and selected device, never the system default agent.
PIN/passkey display/entry and number confirmation are rejected; pair those devices once
in Desktop Mode. Successful pairing does not silently trust or connect a device.
Connect/disconnect are explicit, and Forget requires a second review. Every mutation
checks the device against a fresh BlueZ object list and a powered adapter. Battery is
shown only when BlueZ reports Battery1 Percentage. Device profile/audio routing remains
owned by BlueZ/PipeWire, not a competing daemon. Adapter power/rfkill controls and full
interactive PIN pairing remain follow-ups.

Test on the Ally: refresh, discover a controller/headset, pair a compatible no-PIN
device, connect, refresh its status/battery, disconnect and reconnect. Cancel Forget
first, then confirm it on a spare device. Keep the built-in controls available while
disconnecting another controller. Verify headphones actually play audio; BlueZ
connection success alone is not proof of audio routing. No physical acceptance is
claimed from fixtures.

Protocol reference: [BlueZ Adapter API](https://github.com/bluez/bluez/blob/master/doc/org.bluez.Adapter.rst),
[Device API](https://github.com/bluez/bluez/blob/master/doc/org.bluez.Device.rst),
[Agent API](https://github.com/bluez/bluez/blob/master/doc/org.bluez.Agent.rst).
