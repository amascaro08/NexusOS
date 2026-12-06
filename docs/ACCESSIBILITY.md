# Accessibility and efficient interface — v0.7, extended in v0.8

## v0.8 additions

**High contrast** (Settings → Accessibility): solid panels with bright borders, a thick
white focus ring with a dark inner edge (no glow), brighter secondary text and a plain
background (no game artwork). It does not change streamed video.

**Menu controls**: *Swap A and B in menus* makes B select and A go back in NexusOS menus;
the on-screen button hints swap to match. Games are unaffected (Controller → *Swap A
and B in games* is separate). *Scrolling speed when holding a direction* offers Slow,
Normal (default) and Fast repeat. *Navigation sounds* moved here from Power & appearance.

The interface uses the bundled Inter variable font on Linux so headings and labels have
real weights (previously every weight fell back to one light font).

## v0.7

**Settings → Accessibility** offers Standard, Larger (110%) and Largest (120%) UI
sizes. Changes apply immediately in windowed, fullscreen and Gamescope modes. Automatic
handheld scaling remains the baseline; unusually small windows limit extra enlargement
to keep controller navigation reachable. The existing `NEXUSOS_ZOOM` override remains
authoritative for custom/debug configurations. Interface scale does not request a lower
stream resolution or change video pacing, decoding or upscaling preferences.

**Reduced interface motion** removes hover/focus/growth/toggle transitions and dashboard
background crossfades. Focus outlines and selection remain visible immediately. It
does not alter streamed video or disable necessary status/progress updates. Navigation
sounds remain independently configurable (Accessibility since v0.8).

Turn off **Dynamic dashboard artwork** for a static dashboard background. This skips
background hero-image requests and rendering, while game tiles and previews remain
available. Endurance power mode also uses a static dashboard while existing battery
status reports discharging; it retains the artwork preference on AC. No additional
battery polling or power-setting change is introduced. These controls avoid specific
interface work; actual GPU/power/runtime improvements require a matched Ally test.

**Settings → Notifications** has separate Capture, Connection, Battery and Update toast
preferences. Disabled categories still enter bounded session history; changing a
category removes a currently displayed toast from that category. Do Not Disturb hides
all category toasts. Disabling battery toasts also hides critical battery warnings;
the battery indicator and history remain. Preferences persist across restarts.

All new controls support D-pad/left stick, A and B. Smart Resume reviews scroll and
start focus on Cancel. Screen-reader acceptance remains future work (high contrast and
menu remapping/repeat controls were added in v0.8); this release does not claim
complete accessibility or physical hardware validation.
