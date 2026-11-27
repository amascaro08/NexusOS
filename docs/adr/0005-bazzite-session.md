# ADR 0005 — User-local Bazzite integration

**Status:** accepted

Bazzite's Gaming Mode is `gamescope-session-plus@<client>` (handheld images: `ogui-steam`),
which sources a **user** override at `~/.config/gamescope-session-plus/sessions.d/<client>`;
Bazzite's own `ujust` recipes use that file. NexusOS's optional session writes that override
(after backing up any existing one) to run `nexusos-session`, a wrapper that always falls back
to Bazzite's Steam command (exit, crash, safe mode after 3 failures, explicit request).

Rejected: adding an SDDM session under `/usr/local/share/wayland-sessions` or editing
`/etc/sddm.conf.d` (needs root, changes the login configuration, harder to recover), shipping
a custom Bazzite image (out of scope for the initial release).
