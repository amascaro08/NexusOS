# Security and privacy

NexusOS uses the user's legitimate Microsoft/Xbox authentication and service
entitlements. It does not bypass DRM, subscriptions or remote service limits.
Authentication/reporting credentials must remain local; never put a token in source,
release artifacts, screenshots or an issue. Existing diagnostics sanitise account and
network secrets before export; review a report before sharing. Optional GitHub issue
reporting requires local setup and consent; no periodic issue review is configured.

v0.4 adds no root daemon, new polkit rule, competing hardware manager or arbitrary
privileged command interface. Power changes use the existing supported service and
advertised limits. Bluetooth uses the session's normal system-bus permissions, a
selected-device no-PIN agent and explicit operations; it neither takes over the default
agent nor automatically trusts devices. New device/system snapshots are not persisted
or exported. Steam discovery does not read account files; launch uses a validated
numeric app ID with fixed arguments, never manifest executable/command-line text.

Artwork cleanup only removes reviewed recognised files while idle, rechecking file
identity and session validity. It never recursively deletes an arbitrary user-selected
folder. System update inspection invokes fixed read-only arguments and exposes only
validated version/flag fields. The OS updater and rollback infrastructure remain owned
by Bazzite.

AppImage downloads use the selected release's SHA256SUMS, size/header limits, private
create-new staging, atomic replacement and retained previous images. This detects
corruption but is not independently trusted signing: compromise of the release source
could affect the image and checksum together. Independently anchored signature
verification remains planned. The independent recovery helper has normal user
privileges and preserves credentials unless the existing explicit purge is requested.
Startup health confirms candidate identity/basic UI responsiveness, not security or
complete hardware health. See RECOVERY.md for rollback assumptions and limits.
