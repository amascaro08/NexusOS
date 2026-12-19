# ROG Ally controls

The original ROG Ally (RC71L) and Ally X have **no Xbox button**. NexusOS maps the Ally's own
system buttons instead, based on how InputPlumber (current Bazzite) and Handheld Daemon
(older Bazzite) present them to applications.

## Default mapping

| Ally control | Reaches NexusOS as | On the dashboard | During a stream |
| --- | --- | --- | --- |
| **Command Center** (short press, left of the screen) | Guide button (`BTN_MODE`) | Opens/closes the NexusOS guide | Opens/closes the NexusOS guide — **never** sent to the console |
| **Armoury Crate** (short press, right of the screen) | Guide **+ A** chord (InputPlumber "QuickAccess") | Opens the guide on quick settings | Opens the guide on quick settings; the chord's **A is swallowed** |
| Command Center / Armoury Crate (long press) | On-screen keyboard / QuickAccess2 | Left to the system | Left to the system |
| **M1** (left rear paddle) | Elite paddle `BTN_TRIGGER_HAPPY7` | Opens the guide (default) | Opens the guide (default) |
| **M2** (right rear paddle) | Elite paddle `BTN_TRIGGER_HAPPY5` | Nothing (default) | Nothing (default) |
| **View + Menu** together | both buttons | Opens the guide | Opens the guide; neither button reaches the game |
| A / B | | Select / Back | Game |
| X / Y | | Favourite / Search | Game |
| LB / RB | | Previous / next tab | Game |
| View | | My Xbox | Game |
| Menu | | Advanced settings | Game |
| D-pad, left stick | | Move focus (with repeat) | Game |
| L3, R3, triggers, right stick | | — | Game |

Why the guide acts on **release**: Armoury Crate arrives as "Guide pressed, then A pressed".
Acting on the press would open the guide and then press its first item. NexusOS waits for the
Guide release: if A was pressed during the hold it was Armoury Crate (quick settings), otherwise
Command Center (guide). The A of the chord is never forwarded.

## Configuring

**Settings › Controller**:

* *Guide button opens the NexusOS guide* (default) or *Guide button goes to the console* (the
  console's own guide then opens; use View + Menu or a paddle for the NexusOS guide).
  The guide also has **Press Xbox button on console** to send a single Xbox-button tap.
* *View + Menu opens the NexusOS guide* (on by default; at least one guide shortcut is
  always kept).
* **M1 / M2 paddle**: Nothing, Open NexusOS guide, Open quick settings, Take screenshot (while streaming), Toggle streaming
  diagnostics, or any standard button (A/B/X/Y, bumpers, stick clicks, View, Menu, D-pad).
  The Xbox streaming protocol has no paddle inputs, so paddles can only be remapped.

## Steam Gaming Mode

When NexusOS is launched as a non-Steam game, Steam keeps the Command Center and Armoury
Crate buttons for its own menus and hands NexusOS its "Steam Virtual Gamepad". Keep **Steam
Input enabled** for NexusOS (the default): on Bazzite setups where InputPlumber presents the
Ally as a Steam Deck controller, that virtual gamepad is the only one NexusOS can read
there. Use **View + Menu** for the NexusOS guide (Steam's virtual gamepad does not carry the
rear paddles).

## "No controller detected" in Desktop Mode

Some Bazzite setups make InputPlumber present the Ally as a Steam Deck controller
(`deck-uhid`), which only Steam can read. If NexusOS sees no controller 2 seconds after
starting, it asks InputPlumber (over its D-Bus API, allowed for the desktop user) to
present an **Xbox Elite** controller instead while NexusOS runs (the same happens when the
only controller visible is Steam's "Steam Virtual Gamepad", which carries Steam Input's
remapping and is never used while a real controller is connected), and restores the original
when NexusOS exits. `nexusos --diagnose` shows what InputPlumber presents. Disable the
switch with `NEXUSOS_NO_INPUTPLUMBER_SWITCH=1`.

With the optional NexusOS session (Steam not running) every button above works directly.

## Requirements by system

| System | Command Center / Armoury Crate | Paddles |
| --- | --- | --- |
| Bazzite with InputPlumber (current) | Yes | Yes (Xbox Elite target, the Ally default) |
| Bazzite with Handheld Daemon | Yes in Xbox/Xbox Elite emulation | Yes in **Xbox Elite** emulation; DualSense emulation hides them |
| No controller manager (raw kernel) | Yes — read as the keyboard keys F16 / F19 | Yes — keyboard keys F14 / F15 (F17 / F18 after hhd's firmware remap) |

## RGB lighting

Settings › Lighting: Off (default; NexusOS never touches the LEDs), Static colour, *Match
the selected game* (dominant artwork colour) or *Match the screen* (live video colour,
sampled 5× per second from a 48×27 thumbnail of the decoded frame). Colours fade smoothly
and the original lighting is restored when NexusOS stops driving the LEDs or exits.

Backends: the kernel LED class (`/sys/class/leds/*:rgb:joystick_rings`) when writable —
see the optional udev rule in [`integrations/rog-ally`](../integrations/rog-ally) — otherwise
Handheld Daemon's settings API. InputPlumber has no LED control API at the studied commit, so
on InputPlumber-only systems without the udev rule RGB shows as *Unavailable*.

## Navigation and connection feedback

From v0.1.30, D-pad Up/Down keeps the focused game row visible on Home and Cloud
Gaming; Left/Right moves along a horizontal rail. B returns from a game’s details
to its browsing page and selected tile. If details were opened from Search, B
returns to the same query/result. B closes the top guide/Search/Wi-Fi view without
activating or backing out of controls hidden behind it.

Wake & connect shows a pending connection on Home and My Xbox. **Cancel connection**
stops NexusOS connecting automatically; the Xbox may still finish waking because
the wake command was already sent. Waiting stops after 45 seconds. Refresh My Xbox
and connect manually when the console is ready. Starting a different game or signing
out also clears the old automatic connection intent.

## Experimental local Steam games (v0.4)

In NexusOS's own X11 Gaming Mode, a tracked local Steam window receives normal game
input. The dashboard does not consume it as navigation. Hold **View + Menu for two
seconds, then release**, to return to NexusOS while the game may continue running.
Holding for five seconds retains the emergency Steam switch. Select Show last
launched Steam app from Library to request it again. This is window/focus recovery,
not proof the process exited. Desktop games use the normal window manager. See
STEAM_LIBRARY.md for supported sessions and hardware acceptance. Existing Remote
Play and Cloud Gaming controller mappings remain unchanged.
