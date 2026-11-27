# Gamescope integration

NexusOS runs inside any gamescope session:

* **Steam Gaming Mode** — as a non-Steam shortcut (`nexusos-install steam-shortcut add`).
* **NexusOS session (optional)** — `nexusos-install enable-session` writes a *user* override
  for Bazzite's `gamescope-session-plus@<client>` (normally `ogui-steam`) in
  `~/.config/gamescope-session-plus/sessions.d/`, the same mechanism Bazzite's own
  `ujust configure-opengamepadui` uses. It sets `CLIENTCMD` to
  [`nexusos-session`](../../packaging/linux/nexusos-session), which falls back to Steam.

Inside gamescope NexusOS detects `GAMESCOPE_WAYLAND_DISPLAY`, runs fullscreen and lays the
UI out for 720p logical pixels (1.5× on the Ally's 1080p panel; override with
`NEXUSOS_ZOOM`).
