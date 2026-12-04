# Installed Steam library (v0.4, experimental)

Enable **Library → Enable installed Steam library** to opt in. Refresh reads bounded,
local Steam library/manifests, including listed removable libraries. It does not read
Steam accounts, change installations or authenticate with Steam. Runtime tools are
hidden by name hints unless requested; manifests cannot reliably identify every game.
An installed flag is Steam's report, not proof that files, ownership or compatibility
have been verified. Steam performs those checks and any required updates at launch.

Xbox and Steam identifiers remain separate, including favourites and launch history.
Local history counts launch requests, not process lifetime or play time. Disable the
experimental library to hide it again; favourites and existing files are preserved.

Use the AppImage in Desktop Mode, or NexusOS's **own X11 Gaming Mode** with Steam
installed and configured. Launching from Flatpak or a NexusOS shortcut inside Steam's
Gaming Mode is not enabled. No new DRM or game installer is included. Native and
user-installed Flatpak Steam runtimes are detected where supported.

In NexusOS's own Gaming Mode, a matching X11 `STEAM_GAME` window transfers focus to
the game. Hold **View + Menu for two seconds, then release**, to return to NexusOS;
the game can keep running. Holding for five seconds retains the existing emergency
Steam fallback. Select **Show last launched Steam app** to request it again. Hidden
NexusOS controller sampling continues at 10 Hz for that shortcut without repainting
on game input. Remote streaming keeps its existing dedicated controller path.

Window tracking is not process tracking. Native Wayland windows, unusual launchers,
first-run Steam setup and slow starts can need Desktop Mode. No window within sixty
seconds returns focus; disappearance for five seconds returns focus. A window can
close while its process continues. Streaming Adaptive power does not manage local
games; their existing system/game power settings apply. Physical focus, controller
routing and game-crash recovery remain owner acceptance tests on the Ally.

Offline dashboard access is available from sign-in/loading screens. This is a
session-only choice and preserves stored Microsoft credentials. Xbox services remain
unavailable until explicitly returning to sign-in. Steam's own offline and entitlement
rules continue to apply.
