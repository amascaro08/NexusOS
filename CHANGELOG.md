# Changelog

All notable changes are documented here. Versions follow [Semantic Versioning](https://semver.org).

## Unreleased (Linux enhancements)

Easier to share and set up, plus handheld extras.

- **Install from inside NexusOS.** Opened straight from the download, NexusOS offers
  *Install NexusOS* on the sign-in screen and in Settings › Updates, plus *Install and
  add to Steam Game Mode*. No terminal needed.
- **Report a problem** in Settings › Diagnostics saves your logs and shows a QR code.
  Scan it with your phone to open a GitHub problem report with your version, device,
  mode and install type filled in, then attach the log file.
- **Take screenshot** is a new choice for the M1 and M2 back buttons while streaming.
- **Gyro aiming (experimental, off by default).** Settings › Controller can add the
  handheld's motion sensor to the right stick, always or while the left trigger is held,
  with a strength setting and per-axis invert.
- **More handhelds recognised by name**: Steam Deck (LCD and OLED), Legion Go,
  Legion Go S and MSI Claw, in diagnostics and problem reports.
- **60 Hz screen while streaming (experimental, off by default)** in the NexusOS Gaming
  Mode session, under Settings › Streaming.
- **Get ready when Play is selected** now starts on for new installs.

### Test on the ROG Ally

1. Run the test AppImage from Downloads: the sign-in screen (or Settings › Updates)
   should offer *Install NexusOS*.
2. Settings › Diagnostics › *Report a problem*: a QR code appears; scan it with your
   phone and check the form is filled in.
3. Settings › Controller: set M2 to *Take screenshot*, press it in a stream, then check
   the capture gallery.
4. Settings › Controller › Gyro aiming: choose *While aiming*, hold the left trigger in a
   game and turn the Ally slightly. If it moves the wrong way, use the invert toggles.
5. In the NexusOS session only: turn on *60 Hz screen while streaming* and check the
   display switches during a stream and back after.

### Risks and rollback

Gyro aiming, 60 Hz and the in-app install couldn't be tried on hardware before this
build. Gyro and 60 Hz are off unless you turn them on. Roll back in Settings › Updates.
## Unreleased

No more freezes when Wi-Fi delivers frames in a burst, as on iOS.

- **Half-arrived frames wait out Wi-Fi pauses.** When the link went quiet for longer
  than the frame hold time, frames that were still arriving were thrown away the moment
  the pause ended, and the picture froze until the next keyframe. Time with no packets
  at all (up to 0.6 s per pause) no longer counts against the hold, so the rest of the
  frame arriving after the pause completes it. The per-second log shows `pausesRidden=`.
- **Wi-Fi pauses cost less lag.** In test 6 Ride out Wi-Fi pauses turned glitches into a
  feeling of lag: it held up to 16 frames (a quarter second) and took about six seconds
  to catch up. Now it holds just enough to cover the pause, at most 12 frames (0.2 s),
  starts catching up 0.75 s after the last pause and is back to no delay about a second
  later. With RTP timestamp pacing on Adaptive and Ride out on, there is also no
  standing one-to-two-frame delay any more: Adaptive allows one frame for jitter and
  leaves pauses to the cushion.
- **Starts skip the failed first attempt on consoles that refuse High profile.** Every
  Remote Play start in the Ally's logs failed once ("conflicting ice-ufrag values"),
  waited, and connected on the second try with the standard H.264 profile, about 15 s
  later. NexusOS remembered that only until it closed; it now keeps the console's
  answer in its settings, so later starts go straight to the profile that works.
- **Frame pacing no longer drops to half speed after a burst.** RTP timestamp pacing
  (and Ride out Wi-Fi pauses) times frames from the first one it sees. When that frame
  came in late, such as the first keyframe or a burst after a Wi-Fi pause, every frame
  after it looked early, their release times hit the hold limit and came out of order,
  and every other frame was thrown away: 22 to 30 fps for several seconds with 60
  arriving (Dec 20 logs, builds 4 and 5). After ten frames in a row arrive early, the
  pacer now moves its timing back by the smallest lead it saw.
- **Ride out Wi-Fi pauses** (Settings → Streaming, on by default). On a clean link it
  adds no delay. When Wi-Fi pauses, the frames that arrive late in one burst are played
  out evenly instead of dropped, so the picture runs up to a quarter second behind and
  the next pauses in the same rough patch don't freeze it; after two clean seconds it
  catches up one frame every quarter second. On the Ally the pauses came in runs (Dec
  20: 150 to 240 ms gaps for six seconds after play resumed). It also works on top of
  RTP timestamp pacing set to Adaptive. Stutter lines show *Wi-Fi cushion N frames*
  while it is in use.
- **Sound catches up after a Wi-Fi pause instead of breaking up.** The held-back audio
  arrived at once and filled the 100 ms sound buffer, which then stayed full, so new
  pieces of sound were thrown away one by one long after the pause (256 of them in one
  Dec 20 stream). The player now skips the oldest audio once, down to a third of the
  buffer, and plays on.
- **Diagnostics keep every stutter line of a long stream.** The saved file had only the
  last 1500 log lines, about ten minutes; it now also has up to 600 stutter, recovery
  and focus lines from the whole run, and the end-of-stream line says how many minutes in
  the worst screen stop happened.
- **Packets that arrived are no longer thrown away inside the app.** After a Wi-Fi
  pause the router hands over the held-back packets at once. The WebRTC library passed
  them to the video reader through a queue of 256 packets, and its reader runs on the
  same thread, so a backlog of about a quarter second overflowed the queue and the app
  dropped packets the network had delivered (Dec 20 log: 120 in one burst). The frames
  they belonged to were lost and the picture froze until a keyframe. The queue now
  holds 4096 packets (about four seconds of video, a few MB at most), and the Stream
  check and stutter log count any packets still dropped there.
- **A frozen picture asks for a fresh keyframe after one second, and keeps asking.**
  It waited three seconds and asked once. On Dec 20 the first two keyframe requests went
  unanswered on a bad link and the picture stayed frozen for seven seconds until that
  single late request. Now it asks after one second without a new frame and again every
  two seconds until the picture moves.
- **RTP timestamp pacing can't hold the picture back.** With RTP timestamp pacing on,
  decoded frames go through a pacer that releases them on time. In the Dec 20 log the
  decoder put out 60 frames a second for four seconds while almost none reached the
  screen. If the pacer releases nothing for 0.4 s while frames keep coming, it now
  starts over and shows the newest frame.
- **Menus and the guide over a stream redraw about 60 times a second**, not 125 to 330,
  so they compete less with the video for the GPU and battery. The menu stays current
  because the playing video keeps asking for redraws.
- **A stream presents once per video frame**, the way iOS shows each frame once. The
  window used to present every time anything asked for a redraw: 200 to 370 times a
  second on the Ally for a 60 fps game, and each extra present could wait on the
  display for up to a third of a second, freezing the picture. While a stream plays
  with nothing over it, NexusOS now presents when a new frame is ready, and at least 30
  times a second so the stream controls still move. The stutter log names what asks for
  redraws and how many it skipped.
- **Lighter streaming.** With the stream presenting once per frame, the window still
  worked out the whole screen every time a background part asked for a redraw. While a
  stream plays with nothing over it, those requests now wait for the next video frame
  (at most 33 ms), so the UI does its work about 60 times a second instead of 200 to
  370, which leaves more CPU and battery for the game. Menus, the guide and the stream
  HUD redraw at once as before.
- **More room for decoded frames with Zero-copy video.** The hardware decoder keeps a
  pool of picture buffers, and frames waiting to be shown stay out of it. When showing
  them stalled, the pool ran short and the decoder put out 15 to 30 frames a second
  while 60 arrived. The pool now has 16 spare buffers instead of 6.
- **The decoder takes a burst of frames instead of dropping one.** Frames arrive in
  bursts: Wi-Fi holds packets back and delivers several at once, and every frame that
  waited behind a keyframe is released together when the keyframe completes. The queue
  in front of the decoder had room for only four, so a burst overflowed it, a picture
  was dropped and the stream waited for a new keyframe, whose own burst overflowed the
  queue again. On the Ally that loop ran for six or seven seconds at 15 to 30 fps with
  no packets lost (Dec 19 log). iOS hands every frame to its decoder and never enters
  it. The queue now holds 32 frames, about half a second, and the decoder catches up
  in a few milliseconds.
- **Bigger receive buffer for the stream's network sockets.** Linux gives a network
  socket about 208 KB by default, and Wi-Fi packets count at two to three times their
  size against it. One keyframe (a few hundred kilobytes arriving at Wi-Fi speed) can
  fill it if NexusOS reads a few milliseconds late, and the kernel then throws packets
  away: the game waits for resends or a fresh keyframe, and the picture stutters. iOS
  starts sockets with several times more room. The stream sockets now ask for 4 MB
  (as much as the system allows), and the log says how much they got.
- **Resend requests go in the Wi-Fi video queue.** Packets NexusOS sends back to the
  game (resend requests and receiver reports) are marked as video (DSCP AF41), as iOS
  marks its sockets.
- **`nexusos --enable-network-buffers`** (asks for your password once, in Desktop
  Mode) lets programs ask for up to 4 MB, and keeps that across reboots in
  `/etc/sysctl.d/99-nexusos-network.conf`. Many systems cap a socket at 208 KB, which
  would hold the bigger buffer back. `--disable-network-buffers` removes it again.
- **Settings → Diagnostics shows the install type** (AppImage or Flatpak), whether
  Wi-Fi tuning is set up (without it, Wi-Fi power saving stays on during streams), the
  system's receive buffer limit, and a **Stream check** for the current or last stream:
  seconds with a stutter, the likely cause, packets lost on the network or dropped on
  the device, and how often the screen stopped updating. A photo of it is enough to
  tell what happened; nothing leaves the device.
- **The Flatpak raises its streaming threads' priority** through the desktop's
  Realtime portal; it couldn't reach RealtimeKit from inside the sandbox before, so
  only the AppImage got the boost.
- **The stutter log counts dropped packets.** Each *stutter:* line, and the summary at
  the end of a stream, now says how many packets the kernel dropped because a receive
  buffer was full, so the log shows whether that was the cause.

### Test on the ROG Ally

1. Play a Remote Play stream in Game Mode for 10 minutes or more. When it stutters, open
   the guide, tap Mark stutter, and look at Settings → Diagnostics → Stream check:
   *app queue full* should stay at 0, and a freeze should end within about a second.
2. In Desktop Mode, run `nexusos --enable-network-buffers` once and enter your password.
3. Open Settings → Diagnostics: the receive buffer limit should read 4096 KB.
4. Play a stream for 10 minutes or more, then open Settings → Diagnostics again and look
   at the Stream check: *dropped here, buffer full* should stay at 0.
5. For the full detail, choose Save logs and look for *stream socket receive buffer*
   near the start of the stream (it should say *enlarged*), and for *packets dropped by
   a full receive buffer* in the *stutter:* lines and the *stream ended* line.

### Risks and rollback

A larger buffer uses up to 4 MB more memory per stream socket and can't add delay: it
only holds packets that would otherwise be thrown away. If the system's limit is low,
the log warns and nothing else changes. The system setting only raises the most a
program may ask for; `nexusos --disable-network-buffers` removes it. The WebRTC library
is now a vendored copy (`vendor/webrtc`) with one queue size changed and a counter added;
removing the `webrtc` line from `[patch.crates-io]` goes back to the crates.io copy.
Asking for keyframes more often costs a short rise in bitrate only while the picture is
frozen. Roll back to 0.9.10 in Settings → Updates if anything breaks.

## 0.9.10 — 2026-12-17

Smoother streams on the ROG Ally, and a log line for every stutter.

- **Less background work while a stream plays.** The status bar used to read the
  battery, temperatures, volume, brightness, performance profile and power limit every
  5 seconds. On handhelds some of those reads go through the firmware and can hold up a
  CPU core, others open a system connection or start a program. During a stream they now
  wait 30 seconds (10 seconds with Adaptive power, which needs fresh battery and load
  numbers), and volume, brightness and profile are read only when you change them.
- **Cover art decodes at low priority**, so loading the dashboard's pictures never takes
  CPU time from a stream.
- **Slow status reads are logged** with the time each part took, so a slow battery or
  power-limit read shows up by name.
- **Every stutter gets a line in the log** (target *Stutter*): what was seen (a gap in
  arriving video, video stopping, or the screen itself not updating), with the frames
  drawn, the longest gap, decode time, packets lost and resend requests, ping, bitrate,
  Wi-Fi signal, CPU and GPU load and clocks, and which NexusOS threads used the CPU that
  second, next to the same numbers for the second before. The first 10 seconds after the
  first picture are logged every second, and a summary line follows when the stream ends.

### Test on the ROG Ally

1. Play a stream for 10 minutes or more, long enough to see a few stutters.
2. Right after a stutter, open Settings → Diagnostics and choose Save logs (the file
   goes to your Downloads folder).
3. Look for lines that start with *stutter:* and *slow system status read*.

### Risks and rollback

The cause of the stutter isn't proven: this release removes the most likely Linux-only
source and adds the logs to confirm it. While streaming, the battery and temperature
shown in the guide can be up to 30 seconds old, and a volume or brightness change made
outside NexusOS shows only after the stream. Roll back to 0.9.9 in Settings → Updates
if anything breaks.

## 0.9.9 — 2026-12-17

Play with a mouse and keyboard, and change the keys.

- **Cloud games that support a mouse and keyboard get the real thing**: keys and the
  mouse go to the game as themselves, like on a PC. Which games qualify comes from
  Microsoft's game list (the games marked for mouse and keyboard).
- **Every other game, and all of Xbox Remote Play, gets a controller made from the keys
  and mouse**: W A S D move, the mouse turns the camera, left click is RT, right click is
  LT, Space is A, Ctrl or C is B, R or E is X, 1 or the wheel is Y, Q and F are the
  bumpers, Esc is Menu and Tab is View.
- **Click the game to hand it your mouse** (the pointer hides and stays in the window).
  **F1 opens the guide and frees the mouse**, in a stream and in the menus. Moving the
  free mouse brings the stream controls back.
- **Settings → Mouse & keyboard**: choose Auto, Always as a controller or Off, set the
  look speed, invert the mouse look, and change any key by selecting an action and
  pressing the new key or mouse button. *Reset keys to default* puts the defaults back.
- Page Up and Page Down switch dashboard tabs like LB and RB.

### Test on the ROG Ally

1. With a USB or Bluetooth mouse and keyboard, open Settings → Mouse & keyboard and
   check that Auto is selected and the key list shows the defaults above.
2. Start a cloud game that supports mouse and keyboard (Fortnite, Grounded or Halo
   Infinite). The top bar should read *Mouse and keyboard · F1 guide*. Click the game,
   then try the mouse and keys. If the game ignores them, switch to *Always as a
   controller* and try again, and send the log.
3. Start a cloud game without mouse support, or a Remote Play game. The top bar should
   read *Keyboard and mouse as a controller*. Click the game: the mouse should turn the
   camera and left click should fire.
4. Press F1: the guide should open and the pointer come back.
5. In Settings, select the A row and press J, then check J acts as A in the game.

### Risks and rollback

The real mouse and keyboard messages follow an open-source description of Microsoft's
cloud input format and couldn't be tried against a live game before release. If a
supported game ignores them, *Always as a controller* in Settings avoids them. If the
keys misbehave in the menus, *Off* in Settings turns mouse and keyboard play off;
roll back to 0.9.8 in Settings → Updates if anything else breaks.

## 0.9.8 — 2026-12-17

The living Home from the iOS app, on Linux.

- **A slowly drifting colour background on Home**, taken from the box art of the
  selected game or, with nothing selected, the game you played last. It stays still
  with Reduce motion on, while a game is running, behind menus and when the window
  isn't focused.
- **A Jump back in card at the top of Home** shows your last game or Xbox and how long
  ago it was ("On Living Room · 2 hours ago"), with Resume, Wake & resume or Play on
  your Xbox one press away.
- **A connection light** (green, amber or red, with a few words) on that card, on each
  Xbox in My Xbox and on cloud game pages. It looks at your Wi-Fi signal or wired
  link, whether the Xbox is on Wi-Fi or away from home, and how your last session to
  the same place went. Only the target and the link kind are kept, never a network
  name.
- **A short startup chime** the first time the dashboard opens, and **a light controller
  rumble** when you press A or B in menus. Each has its own toggle in Settings →
  Accessibility, under Navigation sounds. Menu sounds and rumble stay off while a game
  is on screen.
- **The focus ring slides** from one item to the next instead of jumping (it still
  jumps with Reduce motion on).
- **The Friends online row** puts friends you can join first, counts who's online and
  in a game, and shows the art of the game each friend is playing. A on a joinable
  friend starts their cloud game and reminds you to join them from the Xbox guide;
  the same button is on their profile. X opens the profile.

### Test on the ROG Ally

1. Open NexusOS: you should hear a short rising chime once, and Home should show the
   Jump back in card over a slowly moving colour background.
2. Move along the rows with the D-pad: the white focus ring should glide, and A and B
   should give a light buzz. Turn off *Controller rumble in menus* and *Startup sound*
   in Settings → Accessibility and check both stop.
3. Check the light on the card and in My Xbox, then stream a game for a few minutes:
   no menu sounds or rumble during play, and afterwards the card should say how long
   ago you played and the light may mention how smooth the last session was.

### Risks and rollback

Streaming, input mapping and sign-in are unchanged; menu rumble never runs while a
stream owns the controller. The moving background repaints Home about 20 times a
second while it drifts, so watch battery and fan noise on the Ally; Reduce motion
stops it. If anything misbehaves, roll back with Settings → Updates → alternate
build → v0.9.7, the retained previous AppImage, or
`~/.local/bin/nexusos-recovery previous`.

## 0.9.7 — 2026-12-16

A console-style look, to match the iOS app.

- **The new NexusOS logo** (a green ring around an N, as on the app icon) replaces
  the old play badge on the sign-in screen, the library and Settings.
- **Primary buttons are the deep console green with white text**, and buttons,
  cards, chips and the search box have tighter corners in place of pills.
- **The focus ring is white** everywhere (it was lime on the older screens), and a
  little thicker, so the selected item is easy to spot from the sofa.
- **The accent is the logo's bright green** in place of lime, for toggles, progress,
  spinners and section labels.

### Test on the ROG Ally

1. Sign out (Settings → Account), or start offline: the sign-in screen should show the
   green ring-and-N logo, a deep green *Sign in with Microsoft* button with white text
   and square corners.
2. In the dashboard and Settings, move around with the D-pad: the selected item should
   have a white outline everywhere, including the older Library and Settings screens.
3. Toggles, progress bars and spinners should be the bright green, not lime.

### Risks and rollback

This release only changes colours, corner radii, the focus ring and the logo drawing;
streaming, input and sign-in code are unchanged. If something is hard to read, roll
back with Settings → Updates → alternate build → v0.9.6, the retained previous
AppImage, or `~/.local/bin/nexusos-recovery previous`.

## 0.9.6 — 2026-12-12

Fixes from an iPhone log over mobile data with 0.9.5's engine.

- **The Remote Play retry switches address strategy only after a real path failure.**
  It used to switch after any failure during the WebRTC stage. When the console's
  answer to a High-profile offer could not be applied (`conflicting ice-ufrag`), the
  retry then dropped IPv6 and could never connect over mobile data. Now the strategy
  changes only when candidates from both sides were applied and no path confirmed.
- **A console whose answer to the High profile can't be applied is remembered** (until
  NexusOS restarts): later starts to it offer the standard profile from the first
  attempt instead of losing that attempt each time.

### Test on the ROG Ally

1. With *High-quality video profile* on (Settings → Streaming → Remote Play), start
   Remote Play twice. If the first start logs `using the standard profile for it from
   now on`, the second start should connect on its first attempt.
2. Away from home (phone hotspot): start Remote Play; it should connect as in 0.9.5.

### Risks and rollback

A failure before the path check (for example an answer that can't be applied) now
retries with the same address strategy; a network where that answer failure was
really a path problem would retry the same way once. Roll back with Settings →
Updates → alternate build → v0.9.5, the retained previous AppImage, or
`~/.local/bin/nexusos-recovery previous`.

## 0.9.5 — 2026-12-12

Faster Remote Play starts, from timing each connection step in logs from the iPhone app
(which uses the same engine).

- **Offer and candidates are prepared alongside the session start.** NexusOS used to wait
  for the console to accept the session before creating its WebRTC offer and gathering
  network candidates (about 3 seconds). That now runs while the session starts. The STUN
  server the service suggests is used from the next Remote Play start on, since this
  session's suggestion arrives after the offer; Google's STUN server stays the fallback.
- **Gathering stops sooner.** Half a second after the first public (server-reflexive)
  address instead of three seconds; with no public address, after three seconds once any
  candidate is known. Candidates found later still go out with the exchange.
- **The `/connect` sign-in pass is fetched alongside the start** and only waited for
  (up to 20 seconds) if the console asks for that step.
- **A first Remote Play attempt with no path gives way after 8 seconds** (was 30) so the
  retry, which tries the other address strategy, starts sooner. The retry keeps 30
  seconds. Cloud streams are unchanged.
- **One timing line per attempt in the log**: `Connection timing (attempt N, connected):
  cleanup … · session … · console ready … · offer … · answer … · candidates … ·
  connected … · total …`.
- A start that fails before it has a session (for example a rejected sign-in) now also
  closes the offer prepared alongside it.

### Test on the ROG Ally

1. At home on Wi-Fi, start Remote Play a few times and save logs. It should connect on
   the first attempt, a few seconds sooner than 0.9.4. Report the `Connection timing`
   lines.
2. Away from home (phone hotspot): start Remote Play. If the first attempt finds no
   path, the log should show it giving up after about 8 seconds and the retry
   connecting. Report whether a picture appears and the timing lines.
3. Start Remote Play on a console that needs the `/connect` step (first start after
   the console woke): it should still connect.

### Risks and rollback

The offer now exists before the console accepts the session, so this session's STUN
suggestion is only used from the next start; if the first start after launching
NexusOS fails where later ones work, report it with saved logs. A network whose working
path takes longer than 8 seconds to confirm now gets the retry instead; report it if a
first attempt used to connect slowly and now never does. Roll back with Settings →
Updates → alternate build → v0.9.4, the retained previous AppImage, or
`~/.local/bin/nexusos-recovery previous`.

## 0.9.4 — 2026-12-10

Remote Play away from home, from testing the shared engine on an iPhone over mobile
data: the IPv4-only first attempt never found a path, and the same session connected
in under a second once IPv6 was offered.

- **Remote Play retry also tries IPv6.** When the first Remote Play attempt finds no
  network path, the automatic second attempt now opens an IPv6 socket alongside IPv4,
  so networks that reach home mainly over IPv6 (mobile data especially) can connect.
  The first attempt is unchanged and stays IPv4-only: offering both on every attempt
  once let the console pick a path that carried no picture (0.1.13/0.1.14). If IPv6
  can't be opened, the retry falls back to IPv4 only.
- **Quicker connection setup.** Candidate gathering stops waiting three seconds after a
  public (server-reflexive) address is known, instead of waiting about ten seconds for
  a STUN server that never answers on another local address.
- Engine option (used by the iPhone/iPad app on mobile data): start Remote Play with
  every address family and fall back to IPv4-first on the retry.
- **Console commands report refusals.** Turning the console on (or off) now reads the
  Xbox's reply: if it refuses (for example remote features are off), you see the reason
  instead of a silent success.

### Test on the ROG Ally

1. At home on Wi-Fi, start Remote Play a few times: it should connect on the first
   attempt as before, a few seconds sooner. Saved logs may show `sending the candidates
   found so far`.
2. Away from home (phone hotspot): start Remote Play. If the first attempt finds no
   path, the second should log `Gathering IPv4 and IPv6 candidates` and connect. Report
   whether a picture appears and how long it took.
3. With the console asleep, press *Turn on*: it wakes as before, or you now see why it
   was refused.

### Risks and rollback

The first attempt is unchanged, so home Remote Play should behave as in 0.9.3. The
retry now offers IPv6 too; if a retry connects but shows no picture, report it with
saved logs. Candidate gathering stops early only once a public address is known; a
network that needs the slower STUN answer would show fewer candidates in the log.
Roll back with Settings → Updates → alternate build → v0.9.3, the retained previous
AppImage, or `~/.local/bin/nexusos-recovery previous`.

## 0.9.3 — 2026-12-06

Remote Play options from a review of what other Xbox streaming clients tune. Every
new option is **off by default**, so Remote Play behaves exactly as in 0.9.2 until you
turn one on. Settings → Streaming has a new *Remote Play* group, plus two entries under
*Experimental*.

- **Remote Play bitrate.** Ask your console for 25, 30, 40 or 50 Mbps instead of the
  profile's 20 Mbps at 1080p, for a sharper picture in fast scenes on strong home Wi-Fi.
  It applies to Remote Play only, and the *Bitrate ceiling* still caps it. The console
  decides the final rate.
- **Get ready when Play is selected.** When *Play on <console>* (Home) or *Connect*
  (My Xbox) is highlighted, NexusOS connects to the Remote Play service early and checks,
  read-only, that no old session is in the way. If that check was clear in the last 30
  seconds, the start skips its cleanup step. It makes at most one request every 20
  seconds and never runs during a stream.
- **High-quality video profile (experimental).** Offers the console H.264 High profile,
  which Cloud Gaming already uses, for more detail at the same bitrate. If the console
  refuses, the automatic retry connects with the standard profile, so that start takes
  a few seconds longer.
- **Faster loss recovery on home networks (experimental).** When the measured round
  trip is under 20 ms, a lost video packet is asked for again after 20–40 ms instead of
  40 ms, so brief glitches clear sooner. Hold times and the per-packet request limit are
  unchanged, and longer connections behave as before.
- **1440p Remote Play** was already available. The 1080p-limit description now explains
  it: turn off *Limit Remote Play requests to 1080p* and choose *Maximum quality* to
  request 1440p on an external display.

### Test on the ROG Ally

1. With nothing turned on, Remote Play should behave exactly like 0.9.2.
2. *Remote Play bitrate* → 30 Mbps, then 40 Mbps: in streaming diagnostics, compare the
   received bitrate and picture in a fast game against *Profile default*. If it
   stutters, step back down.
3. *Get ready when Play is selected* on: highlight *Play on <console>*, wait a moment,
   press A. Compare the launch-screen time and the *Latest setup attempt* line with it
   off. Saved logs show `Remote Play pre-start check` and `skipping cleanup`.
4. *High-quality video profile* on: start Remote Play. Either it connects first time
   (compare detail in dark or busy scenes), or the log shows `Retrying with the standard
   H.264 profile` and it still connects. Report which.
5. *Faster loss recovery* on, at home: play for ten minutes and compare glitches and
   the *Retransmission requests (NACK)* count in diagnostics with it off.

### Risks and rollback

A higher bitrate can stutter on weaker Wi-Fi; set it back to *Profile default*. If the
console rejects High profile, every start pays one retry; turn that option off. Faster
loss recovery sends repeat requests a little sooner on home networks only. Roll back
with Settings → Updates → alternate build → v0.9.2, the retained previous AppImage, or
`~/.local/bin/nexusos-recovery previous`.

## 0.9.2 — 2026-12-06

Faster connection setup. Picture, audio, power and controls are unchanged.

- **Quicker connection steps.** While a session starts, NexusOS checks for the service's
  answer much sooner: the first checks come a quarter of the usual interval apart, then
  half, then the regular pace. This applies to session start-up, console sign-in, the
  video/audio setup (SDP) and the network path (ICE). An answer that arrives after 300 ms is
  now seen at about 300 ms instead of up to a second later. It adds only a few extra small
  requests per step, and none of the time limits got shorter.
- **No long stall before start.** Clearing an old session left behind by a previous run
  now gives up after 6 s instead of waiting for a slow network's full timeout.
- The streaming diagnostics overlay's *Latest setup attempt* line shows when each step was reached,
  so start-up times can be compared without exporting logs.

### Test on the ROG Ally

1. Update to 0.9.2 and start Remote Play to your console a few times (home Wi-Fi, then a
   hotspot if possible). Note the time on the launch screen when the picture appears and
   compare with v0.9.1; the *Latest setup attempt* line in streaming diagnostics lists each step.
2. Start a Cloud Gaming title, including one with a queue: the queue estimate still
   shows and the game still starts.
3. Quit a stream and immediately start another: it starts normally (the old session is
   cleared).

### Risks and rollback

The early checks add a few extra small requests in the first two seconds of each
connection step; if the service ever rate-limits them, the start could fail where it
used to succeed. Roll back with Settings → Updates → alternate build → v0.9.1, the
retained previous AppImage, or `~/.local/bin/nexusos-recovery previous`.

## 0.9.1 — 2026-12-06

FSR review: newer FSR versions cannot run on a video stream, so NexusOS keeps FSR 1.0
and now applies it where it was missing. See [image notes](docs/IMAGE_ENHANCEMENT.md).

- **Sharpening at native size.** When the stream already matches the screen (1080p
  Remote Play on the Ally's 1080p panel), FSR used to do nothing. With an FSR preset,
  NexusOS now runs FSR's RCAS sharpening once at native size. The diagnostics overlay
  shows `1080p RCAS`. Settings → Display → *Sharpen when not upscaling* turns it off;
  the Native preset never sharpens.
- **No upscaling past your screen.** The FSR target is now capped at the size of the
  video area, so *FSR crisp* no longer renders 1440p on a 1080p panel only to shrink it
  again — less GPU work, same picture. External 1440p/4K displays still get the full target.
- FSR 2/3/4 need the game engine's depth, motion vectors and camera jitter (FSR 4 also
  needs RDNA 4 graphics); a video stream has none of these, so they are not used.

### Test on the ROG Ally

1. Update to 0.9.1. Remote Play at 1080p with *FSR gentle*: turn on streaming diagnostics
   and confirm `1080p RCAS`; edges and text should look slightly crisper than v0.9.0
   without halos. Toggle Settings → Display → *Sharpen when not upscaling* to compare.
2. Cloud Gaming at 720p with *FSR gentle*: diagnostics show `720p → 1080p FSR` as before.
3. *FSR crisp* on the built-in screen: the overlay shows `→ 1080p`, not `→ 1440p`; on an
   external 1440p display (Desktop Mode) it shows `→ 1440p`.
4. Native preset: no `RCAS`/`FSR` label. Compare GPU timing (overlay) and ten-minute
   battery discharge between Native and FSR gentle in the same scene if you want numbers.

### Risks and rollback

Native-size sharpening adds one light GPU pass per frame when an FSR preset is used and
the stream is not upscaled; turn it off in Settings → Display or choose Native. Some
streams with heavy compression artefacts may look noisier when sharpened. Roll back
with Settings → Updates → alternate build → v0.9.0, the retained previous AppImage, or
`~/.local/bin/nexusos-recovery previous`.

## 0.9.0 — 2026-12-06

Social part 2 and a second round of interface polish. Streaming, power and audio
behaviour are unchanged; faster Remote Play start is planned for a follow-up once
startup timing exports are available.

- **Friend profiles.** Select a friend (Social tab or Home's *Friends online*) to see
  their gamercard — online status, Gamerscore, bio — and their recent games with your
  progress side by side; games you both play come first. Select a game for your own
  achievements in it. What appears depends on their Xbox privacy settings.
- **Playing now.** Game pages show friends playing that game right now.
- **Friends online notifications (opt-in).** New *Friends online* category in Settings →
  Notifications, off by default. When on, the friend list refreshes every three minutes
  on the dashboard — never while streaming — and friends who came online are announced.
  Do Not Disturb hides the pop-up; during play it goes to history quietly.
- **Guide → Friends.** A new guide page with who is online and, during a linked cloud
  game, its achievement progress, recent unlocks and what's next (secret ones hidden),
  without leaving the stream; *Open Social* goes to the full tab.
- **One on-screen keyboard.** Search now uses the same full keyboard as Wi-Fi passwords
  (capitals, digits, symbols, Space/Delete).
- **Settings rows explain themselves.** Toggles and the bitrate row show their
  explanation inside the row instead of loose text underneath.
- **Customisable Home.** Settings → Home screen shows, hides and reorders the Jump back
  in, Friends online, Favourites and Recently added rails. Greeting and Play stay first.
- **Richer game page.** Genre / player / year chips, an *About* section and the store's
  screenshots in the free column.
- **Smoother navigation.** A short fade-in when the page changes; none with Reduced
  motion.

### Test on the ROG Ally

1. Update from v0.8.0 and confirm 0.9.0 in Gaming and Desktop Mode; Home, Social,
   Library and Settings render and navigate with D-pad, A, B and LB/RB.
2. Social → select a friend: gamercard and their games load; shared games are first with
   both progress bars; select a game for your achievements; B returns step by step.
   A friend with private game history shows a clear message instead of an error.
3. While a friend plays a cloud game you have, open that game's page: *<friend> is
   playing this now* appears.
4. Settings → Notifications → enable *Friends online*; wait on Home while a friend signs
   in (up to ~3 minutes): a pop-up appears. Enable Do Not Disturb: no pop-up, history
   still records it. During a stream nothing is checked.
5. During a cloud game, open the guide → *Friends*: online friends and the game's
   progress/unlocks show; the stream keeps running; *Open Social* opens the tab.
6. Search (Y): type capitals and a symbol with the controller; results still match.
   Wi-Fi password entry behaves as in v0.8.
7. Settings → Home screen: hide Friends online, move Favourites up; Home follows and the
   change survives a restart.
8. Game page: chips, About and screenshots look right at 1080p and in Gaming Mode's
   internal resolution. Toggle Reduced motion: page changes no longer fade.

### Risks and rollback

Friend profiles use the same undocumented Xbox Live services as v0.8 (TitleHub for
another player's history); privacy settings can hide data. *Friends online* polling is
opt-in and stops during streams. Settings rows now show their descriptions inside the
row; no settings were removed. Home order/visibility settings are new and ignored by
older versions.

Roll back with Settings → Updates → alternate build → v0.8.0, the retained previous
AppImage, or `~/.local/bin/nexusos-recovery previous`. Settings, sign-in, captures and
pairings are preserved.

## 0.8.0 — 2026-12-06

A premium, clearer dashboard, read-only Xbox friends and achievements, and accessibility
and robustness polish. Streaming, power and audio behaviour are unchanged.

- **Look and feel.** Bundled Inter variable font gives Linux real bold/semibold weights
  (egui's own font has a single light weight). Glass card surfaces with hairline borders,
  softer corners, an outer focus glow that never covers artwork, filled controller-button
  hints, bold section headings and soft tile shadows. Every Settings category has its own
  icon (Wi-Fi, Bluetooth, battery, drive, download, bell, camera, accessibility, sliders,
  TV and more).
- **Home.** A greeting header with the console's status and the main actions in one row:
  *Play on <console>* (or *Return to <game>*) and *Browse cloud games*. Shortcut tiles
  that duplicated the tabs are gone. A *Friends online* rail appears when friends are on.
- **Clearer menus.** Settings home is grouped into Play, Device, Connections, Media &
  alerts, System and Advanced. Streaming settings are grouped (Quality, Playback, Network,
  Decoding, Experimental, Diagnostics) and the six bitrate rows became one. Controller
  settings are grouped. My Xbox focuses the console's Connect button first (Refresh moved
  below). Library shows games and filters first; PC streaming and Steam sit under *More
  sources*. Featured rails top-align large and small tiles. The guide has a segmented
  Game / Quick settings / Network switcher and no redundant *Close guide* entry.
- **Social tab (new).** Friends with online status and what they're playing; recent games
  with achievement progress; per-game achievement lists (secret ones stay hidden). Game
  pages gain *Achievements*; the guide gains *Friends & achievements*. Read-only, loaded
  only while shown (friends ≤ 1/min, progress ≤ 1/2 min), memory only, cleared on
  sign-out, can be turned off in Account. See [Social](docs/SOCIAL.md).
- **Accessibility.** High contrast; *Swap A and B in menus* with matching hints; Slow /
  Normal / Fast scrolling repeat; navigation sounds moved to Accessibility.
  See [accessibility](docs/ACCESSIBILITY.md).
- **Robustness.** If NexusOS didn't shut down normally (crash, killed, power loss), Home
  offers *Save logs* once. A regression test now fails if any idle dashboard tab keeps
  redrawing (battery).

### Test on the ROG Ally

1. Update from v0.7.0 and confirm 0.8.0. Check Home, Cloud Gaming, My Xbox, Social,
   Library and Settings in Gaming Mode and Desktop Mode: text should look crisp with clear
   bold headings; focus rings visible on every focused item; D-pad, A, B and LB/RB work.
2. Home: *Play on <console>* is selected first and connects in one press (wake works from
   standby). With a stream minimised, *Return to <game>* replaces it.
3. Social: friends load with correct online status and current game; Refresh updates them.
   Open a game in Achievements: unlocked items show dates and Gamerscore; secret locked
   ones stay hidden. B returns to Social. Open a Cloud game's page: *Achievements* opens
   the same list. During a cloud game, guide → *Friends & achievements* opens that game's
   achievements with the stream still running; return with the guide.
4. Settings → Account → turn off *Show friends and achievements*: the Social tab explains
   and offers to re-enable; the Home friends rail disappears.
5. Settings → Accessibility: High contrast (plain background, bright borders, thick focus
   ring) in Gaming and Desktop Mode; *Swap A and B in menus* (B selects, A goes back, hints
   swap; games unaffected); each scrolling speed; navigation sounds toggle.
6. Robustness: while NexusOS runs, kill it (`pkill -9 nexusos`) and reopen: Home shows
   *NexusOS didn't close normally last time*; *Save logs* writes a file to Downloads and the
   card disappears. Quit normally and reopen: no card. View + Menu held 5 s to Steam must
   not trigger the card next time.
7. Battery: compare ten minutes idle on Home against v0.7.0 with matched brightness and
   power mode; report only measured differences.

### Risks and rollback

Social uses undocumented Xbox Live endpoints; if they change, the Social tab shows an
error and the rest of NexusOS is unaffected — turn it off in Account. Friends' gamerpics
load like game artwork. The new font adds about 0.9 MB. The unclean-shutdown card can also
appear after a power loss or forced reboot; dismiss it. Layout changes moved some rows
(navigation sounds, Advanced group, Library sources); nothing was removed except the
redundant Home shortcut tiles and the guide's *Close guide* entry (B closes the guide).

Roll back with Settings → Updates → alternate build → v0.7.0, the retained previous
AppImage, or `~/.local/bin/nexusos-recovery previous`. Settings, sign-in, captures and
pairings are preserved; the new settings are ignored by v0.7.0.

## 0.7.0 — 2026-12-05

Add optional Smart Resume and controller-first accessibility controls while retaining
native playback and existing battery modes. Audio enhancement remains deferred.

- Optional Settings → Smart Resume remembers one session after connected video,
  with a private bounded bookmark and account-bound Xbox continuation. Home → Continue
  Playing always reviews before launching after an app restart. Recheck current
  console/cloud availability; PC launch rechecks its saved host/certificate/app.
- Review current versus saved requests. Explicit saved-setup restoration preserves
  power/privacy/UI settings and Previous setup; unsupported restart changes, stale
  reviews and failed settings writes cannot launch. No remote game-memory claim.
- Stop input/playback cleanly before suspend, then optionally wait for network,
  matching authentication and old-session teardown. Cancel stale wake intent on new
  launches, sign-out/account changes, disabled providers or a one-minute deadline.
  A visible Home cancel action is available while waiting.
- Accessibility → Standard/Larger/Largest UI size, reduced interface motion and
  dynamic/static dashboard artwork. Static mode skips background hero requests;
  Endurance also uses it on known battery discharge without reducing source quality.
- Category-specific notification toasts retain bounded history, with Do Not Disturb
  as an overall override. Preferences persist. No new network polling, idle scans,
  public telemetry or audio processing is added. Hardware battery gains are unmeasured.

### Test on the ROG Ally

1. Update from v0.6.0 and confirm 0.7.0. Restart in Gaming Mode; test Home/Settings,
   D-pad scrolling/B-back, Xbox locally/on the hotspot, Cloud Gaming, guide/input and
   screenshot/gallery. Turn off the Xbox-connected physical controller for input tests.
2. Enable Remember connected session in Smart Resume. Connect Remote Play until the
   picture appears, disconnect and restart NexusOS. Continue Playing should review
   the remembered Xbox without auto-starting. B must cancel; then test current settings
   and saved-setup restore. Try Cloud too; unavailable titles/consoles need clear feedback.
3. Change a harmless quality request before restoring the saved setup. Check Previous
   setup and confirm power, privacy and UI preferences remain unchanged. Sign out and
   verify Xbox continuation is hidden until the matching account signs in again.
   Forget/disable Remember should remove the bookmark without removing other data.
4. Suspend during Xbox playback, then wake after Wi-Fi becomes ready. Check one
   reconnection, picture/audio and controls. Repeat with network unavailable: cancel
   on Home or choose a different game, and verify the old session does not start later.
   Disable Reconnect after sleep and confirm the stream closes without auto-restarting.
5. Try all three UI sizes in Gaming and Desktop Mode, including a 720p Gamescope
   internal mode if already configured. Check the top bar, category hub, review scroll,
   focused rows, touch and B/back. Enable Reduced motion; streamed video should stay
   unchanged. Restore Standard if a custom window/display layout becomes cramped.
6. Compare dynamic/static artwork and Endurance on battery/AC. Keep brightness,
   refresh, source quality and power mode matched when measuring ten-minute discharge
   and frame timing against v0.6.0. Compare interface changes separately from TDP changes.
7. Disable Capture toasts and take a screenshot: it must save and enter history quietly.
   Check category preferences and Do Not Disturb survive restart. Keep Battery toasts
   enabled if you want low-battery popups; disabled categories remain in local history.
8. Optional PC: remember a connected session, restart/Browse offline, review Continue,
   connect/cancel and check guide input, native retry and subsequent Xbox playback.

### Risks and rollback

Live Smart Resume/account/suspend behaviour and original-Ally energy acceptance remain
unverified. Resume creates a fresh connection and cannot preserve Xbox/cloud/PC game
memory or guarantee source availability. Remembering is off by default. The private
bookmark is separate from authentication; corrupt/unsafe data is preserved and reported.
Saved decoder/presentation changes require manual application and restart. PC streaming
remains experimental and disabled by default. High contrast, full social integration,
recording/replay and audio enhancement remain future work.

Reduced motion/static backgrounds target interface work; no battery-runtime or latency
improvement is claimed without physical measurement. Do Not Disturb and disabled
Battery toasts suppress low-battery popups. The existing NEXUSOS_ZOOM override takes
precedence over UI-size settings.

Restore Standard UI, dynamic artwork or prior notification preferences in Settings.
Disable Remember and/or wake reconnection if needed. Roll back with Settings → Updates
→ alternate build → v0.6.0, the retained previous AppImage, or
`~/.local/bin/nexusos-recovery previous`. Captures, pairing and authentication data are
preserved. See [Smart Resume](docs/SMART_RESUME.md), [accessibility](docs/ACCESSIBILITY.md)
and [recovery](docs/RECOVERY.md).

## 0.6.0 — 2026-12-05

Add native source screenshots, a controller-friendly capture gallery, local
notification history and conservative experimental PC-stream recovery. Audio
expansion stays deferred; existing Xbox streaming and power modes remain intact.

- Guide → Take screenshot saves a recent decoded source frame as PNG in the XDG
  Pictures folder, under NexusOS/Screenshots. Readback/encoding happen only on request,
  on a bounded background job; captures omit NexusOS overlays and precede FSR.
- Guide/Settings → Captures supports on-demand listing, preview, folder access and
  reviewed permanent deletion. Nested B/back cancels review before leaving preview.
  Private Unix files, safe names, symlink/hardlink rejection, free-space checks,
  bounded image dimensions/decoding and atomic publication protect local storage.
  Flatpak gets access only to the dedicated NexusOS Pictures subfolder.
- Guide/Settings → Notifications keeps 64 local session events: capture outcomes,
  connections, interruptions, battery thresholds and updates. Persisted Do Not Disturb
  hides notification toasts, including battery warnings, while retaining history.
  Routine notifications stay quiet during gameplay; no new polling or telemetry upload.
- Experimental native PC streaming can recover an interrupted established session
  using fresh authenticated launch/resume keys. Retry delays are 1/3/7 seconds, with
  at most three unstable recoveries; 30 seconds with fresh video rearm the budget.
  Preparation/authentication failures stop instead of looping. Disable Streaming →
  Automatic reconnection or disconnect to cancel; the host app is never implicitly quit.
- Keep input inactive through PC teardown/retry and preserve source-specific metrics.
  Late setup events cannot overwrite an already-connected status. Image-preset
  detection avoids cloning all settings while Display is drawn. No measured energy
  improvement is claimed.

### Test on the ROG Ally

1. Update from v0.5.0, confirm 0.6.0, restart in Gaming Mode and check Home, Settings,
   D-pad scrolling, B/back, Xbox Remote Play locally and on the phone hotspot, and Cloud
   Gaming. Test buttons/sticks/guide; turn off the Xbox-connected physical controller.
2. During a stream, open the guide and Take screenshot. Check the saved notification,
   open Capture gallery, preview, cancel deletion with B, then review/delete a test
   screenshot. Confirm the PNG is the source resolution (for example 720p), with no
   NexusOS guide/HUD. Repeat with FSR on/off and, separately, experimental DMA-BUF if
   normally used. Ordinary streaming must work after returning from the gallery.
3. In Desktop Mode confirm Pictures/NexusOS/Screenshots contains the PNG; copy one
   elsewhere before deleting. Try a busy/low-space or unavailable-folder scenario only
   in a disposable test location; failure must not remove existing captures. If using
   Flatpak, check saving/reopening after restart with its narrow Pictures permission.
4. Open Notifications, check capture/connection history, enable Do Not Disturb and take
   another screenshot: it must save and enter history without a toast. Restart to verify
   the preference survives and session history clears. Disable it again if desired.
5. Optional Sunshine PC: start 720p60/10 Mbps, play for a minute, interrupt connectivity
   briefly and restore it. Confirm a bounded retry, fresh picture/audio/input and guide
   isolation. Disconnect during a pending retry, verify no later automatic launch, then
   test Xbox again. An unavailable/unpaired/changed-certificate host must stop clearly.
6. Compare an uninterrupted ten-minute Xbox session against v0.5.0 with matching
   brightness, refresh, source quality and power mode; record frame timing, visible
   stutters and stable battery discharge. Compare capture moments separately. Export
   diagnostics for regressions; captures/notification contents must not be uploaded.

### Risks and rollback

Original-Ally capture/VA-API/DMA-BUF, PC reconnection and energy acceptance remain
unverified. Screenshot readback/PNG encoding may briefly increase work; source images
do not include FSR output. Recording/replay, PC discovery/wake and Xbox social
notifications remain unimplemented. Gallery previews/scans are bounded and do not
show every file in very large folders. Do Not Disturb also suppresses battery toasts.
Native PC streaming remains disabled by default; automatic recovery only follows an
established connection and cannot guarantee connectivity or restore remote game memory.

Disable automatic reconnection or the PC provider if needed. Restore v0.5.0 using
Settings → Updates → alternate build, the retained previous AppImage, or
`~/.local/bin/nexusos-recovery previous`. Captures and pairing data remain on disk;
rollback does not delete them. See [capture/notification limits](docs/CAPTURES_AND_NOTIFICATIONS.md),
[PC setup](docs/PC_STREAMING.md) and [recovery](docs/RECOVERY.md).

## 0.5.0 — 2026-12-05

Add an opt-in native PC-streaming provider and reversible image presets while keeping
the working Xbox path, existing battery modes and audio processing defaults intact.
PC playback remains experimental until real Sunshine-PC/original-Ally acceptance.
Audio enhancement/DSP expansion remains deferred by owner priority.

- Library → PC streaming: controller address keypad (including paste), one-time PIN
  pairing, private saved hosts, app listing and native launch/resume. It also works
  through Browse offline without a Microsoft login. No separate Moonlight frontend
  or browser wrapper is required on the Ally.
- Reuse the existing bounded H.264 decoder, original RTP timing, mailbox/pacer, GPU
  renderer, controller remapping/guide/focus handling and stereo Opus playback.
  Isolate providers so late Xbox callbacks and old native input tokens cannot enter
  a new session. Stop audio output when a PC session ends. Native readiness and
  completion remain authoritative if a UI event is dropped; hidden PC video avoids
  per-frame dashboard redraws.
- Request 720p/1080p, 30/60 FPS and per-host bitrate presets; refuse a different active
  host app instead of quitting it. Disconnect leaves the app running. Saved-PC
  removal requires review and preserves the separate client identity.
- Keep PC host work on demand, without idle scans or artwork/network polling. PC
  counters are labelled separately; unavailable Xbox RTT/loss/REMB or display timing
  are not invented. Xbox adviser/profile learning and public Xbox stutter capture do
  not consume PC session metrics. Existing Adaptive/Performance/Balanced/Endurance
  modes remain; Adaptive holds when qualified evidence is unavailable.
- Display → Native / FSR gentle / FSR crisp uses existing spatial processing with
  explicit output targets and reversible settings. Current custom settings stay
  unchanged until selection; no automatic source-quality reduction is introduced.
  Frame interpolation remains research, with no active or placeholder control.
- Pin native transport sources/licences and validate their SHA-256 inventory. Harden
  bounded HTTP/XML, certificate pinning, cancellation and callback ownership; use
  patched quick-xml 0.41.0. Packages declare their OpenSSL 3 runtime requirement.

### Test on the ROG Ally

1. Update from v0.4.1, confirm 0.5.0, then restart NexusOS in Gaming Mode. Test Home,
   Library, Settings, D-pad scrolling and nested B/back. Leave the new PC provider
   disabled first; existing startup, Xbox authentication and update restart must work.
2. Play Xbox Remote Play locally for ten minutes, then through the phone hotspot.
   Compare connection time and stability, test all buttons/triggers/sticks, guide and
   reconnect. Turn off the physical Xbox controller during input comparison. Check
   Cloud Gaming too; submit Xbox stutter diagnostics if a pause recurs.
3. In Display, compare Native, FSR gentle and FSR crisp on the same scene. Check text,
   colour and sharpening; compare reported GPU timing and stable battery discharge
   with brightness, refresh, source quality and power mode held constant. Try existing
   Balanced/Endurance separately. No battery/runtime improvement is claimed yet.
4. Optional with a Sunshine PC: enable PC streaming, enter its LAN IP, cancel PIN
   pairing with B, then pair successfully. Load apps, start Desktop at 720p60/10 Mbps,
   then 1080p60/20 Mbps. Test stereo audio, controller axes/buttons, guide input
   isolation, Home/Resume and disconnect. The PC app should remain running. Try the
   same active app again; another active app must produce a clear refusal.
5. Check PC preferences/pairing survive restart and Desktop/Gaming Mode. Review local
   removal, B/cancel, unavailable host and changed-certificate errors. Export diagnostics
   and verify no PIN, PC address, certificate or encryption key appears. Test ordinary
   Xbox playback again after leaving a failed PC attempt.
6. For rollback confidence, verify the retained previous AppImage and independent
   recovery before relying on the new version. Keep the previous build downloadable.

### Risks and rollback

Native PC streaming is disabled by default and has not been validated on an actual
Sunshine PC/original Ally. This initial path is H.264 SDR, stereo and one controller,
with numeric host entry and manual retry after a failure; discovery, remote wake,
HEVC/HDR, microphone, sustained rumble and automatic PC recovery remain limited or
unimplemented. A host pairing prompt may need dismissing after cancellation. Advanced
frame generation/temporal cleanup is not implemented. Local image presets may change
GPU cost; device power savings and picture quality remain unmeasured.

Disable PC streaming to return to the existing providers. Restore prior local image
settings in Display/Advanced settings. Use Settings → Updates → alternate build to
install v0.4.1, or the retained previous AppImage/recovery launcher. If necessary run
`~/.local/bin/nexusos-recovery previous` or use the previous AppImage directly. Separate PC
pairing data is preserved across ordinary settings reset/rollback. See
[PC setup/limits](docs/PC_STREAMING.md), [image choices](docs/IMAGE_ENHANCEMENT.md) and
[recovery](docs/RECOVERY.md). First upgrades from pre-v0.4 still have the documented
previous-image retention caveat.

## 0.4.1 — 2026-12-05

Continue independent-shell usability while preparing v0.5.0. Audio enhancements remain
last; native Xbox playback and existing power-mode defaults are preserved.

- Add explicit native Bluetooth adapter power controls. Review power-off before
  confirming that all devices on that adapter, including controllers/headphones,
  may disconnect. B/Keep Bluetooth on cancels without a power change.
- Add discovery progress and a Cancel action that bypasses the busy maintenance
  queue. Leaving the Bluetooth page, opening the guide/advanced settings, starting
  gaming or suspending requests scan cancellation. Releasing the owned discovery
  session does not stop a scanner owned by another application.
- Show Starting/Searching/Stopping and wait for system confirmation rather than
  claiming a request already succeeded. Fresh adapter checks reject stale targets;
  power changes remain explicit and blocked during tracked gaming. No idle poll,
  automatic radio shutdown, new privileged helper or measured battery-saving claim.
- Add deterministic discovery ownership/cancellation/deadline/error tests, busy-queue
  cancellation tests and controller power-off review/Back coverage.

### Test on the ROG Ally

1. Check normal home/hotspot Remote Play and Cloud Gaming, controls, guide and
   sleep/reconnect with the same settings as v0.4.0.
2. Open Settings → Bluetooth → Refresh. Review Turn off, cancel with B and Keep
   Bluetooth on, and verify your devices remain connected. Keep touch/built-in
   controls available, then confirm power-off on a suitable adapter. Turn it on
   again, refresh and reconnect your spare controller/headphones.
3. Start discovery, cancel while searching, and verify Stopping changes to a result
   rather than freezing navigation. Repeat and leave with B, switch tabs, open the
   guide, start gaming or suspend. Confirm a new scan can start after completion.
4. Compare reported power/device state with Bazzite's Bluetooth settings. An off or
   blocked radio and denied permissions must not be shown as successful power-on.
   Test alongside another scanner: NexusOS cancellation should release its own scan,
   while the system may still report discovery active for the other client.
5. Update in NexusOS Gaming Mode, leave the UI running at least twenty seconds, and
   confirm it remains in NexusOS. Check retained-copy recovery before relying on it.

### Risks and rollback

A Bluetooth power-off can disconnect your controller and audio. Built-in/touch input
must remain available. Hardware blocks or permissions can refuse changes, and system
D-Bus request/confirmation time can exceed the fifteen-second search window. PIN/passkey
pairing remains in Desktop Mode; no new audio processing is included. No physical Ally
Bluetooth or battery benefit is claimed from software tests.

Choose v0.4.0 in Settings → Updates → Choose another build, or close NexusOS and use
`nexusos-recovery previous` / `restore-previous` if a retained copy exists. The first
upgrade performed by a pre-v0.4 updater cannot retroactively preserve its old image;
use the downloaded new AppImage's `--install` before that first upgrade for retention.

## 0.4.0 — 2026-12-04

Begin the **independent gaming-shell** release series with guarded streaming power
modes, local Steam access, Bluetooth management, storage and independent recovery.
Audio expansion remains last. Existing streaming settings and native playback are
preserved; experimental features require opt-in.

- Add **Performance / Balanced / Endurance** streaming APU limits (25/15/10 W, clamped
  to valid advertised limits). Manual remains the default. **Adaptive**, experimental
  and opt-in, uses fresh quality/load/thermal/battery evidence, conservative one-watt
  trials, cooldowns, bounded attempts and ownership-preserving conditional rollback.
  It does not lower selected video quality. [Policy and limits](docs/POWER_MODES.md).
- Add offline dashboard access without deleting Microsoft credentials, and an opt-in
  installed Steam library with separate source IDs, favourites, launch records, bounded
  local discovery and supported Steam runtime launch. Own X11 Gaming Mode supports
  experimental game-window focus and a View + Menu return chord. Hidden dashboard
  input remains sampled for escape without repainting for game input. Desktop launch
  uses the normal window manager. [Capabilities and restrictions](docs/STEAM_LIBRARY.md).
- Add on-demand BlueZ refresh, short discovery, connect/disconnect, selected-device
  no-PIN pairing, reported battery and reviewed Forget. No default-agent takeover,
  automatic trust or idle polling. PIN/passkey pairing and adapter power controls
  remain outside this increment. [Bluetooth](docs/BLUETOOTH.md).
- Add filesystem capacity inspection and a reviewed, artwork-only cache cleanup with
  changed-file/symlink/session guards. Account data, captures and logs are preserved.
  [Storage](docs/STORAGE_MANAGEMENT.md).
- Show read-only Bazzite deployment versions, reported booted/staged/pinned state and
  cached update metadata. This is not a remote update check or native OS update
  installer; use Bazzite's updater for system changes. [System status](docs/SYSTEM_UPDATES.md).
- Retain the previous AppImage with bounded verified downloads, free-space checks,
  create-new staging and atomic replacement. Add a bundled, user-local independent
  recovery helper, candidate-specific startup acknowledgement and bounded rollback
  supervision after repeated failed graphical startup. Legacy builds remain selectable.
  [Recovery and commands](docs/RECOVERY.md).
- Extend deterministic tests for power ownership/evidence, Steam manifests and source
  isolation, hidden input/escape, controller review/Back, storage review expiry,
  installer/launcher retention and startup recovery. Package checks use the existing
  AppImage/Flatpak pipeline; no Xbox credentials are needed in CI.

### Test on the ROG Ally

1. Start with **Manual power settings** and Steam integration disabled. Compare normal
   home Wi-Fi and hotspot Remote Play/Cloud Gaming with v0.3.6: connection time, actual
   source resolution, visible pauses, controls, guide, reconnect and suspend/resume.
   Keep a competing physical Xbox controller off during Remote Play input tests.
2. While disconnected, select each supported fixed power mode. Verify the effective
   APU cap and original-cap restoration after disconnect. Repeat on battery and AC.
   Keep scene, brightness, refresh, audio, network and quality matched; record battery
   watts separately from APU watts. Missing system controls must show as unavailable.
3. Opt into **Adaptive** on battery for a steady several-minute session. Keep menus
   closed during observation. Check the explanation and effective cap, preserve source
   resolution/FPS, and record visible pauses, stage timings, audio, load and battery draw.
   Open/close the guide, disconnect/reconnect and test restoration. Missing evidence may
   legitimately prevent a trial; do not treat that as measured battery improvement.
4. Choose offline access, browse settings, then return to Microsoft sign-in. Enable
   Steam in Library, refresh native/removable libraries, open details, favourite and
   search. Launch a configured Steam game in Desktop Mode, then the independent X11
   session: test game controls, **View + Menu for two seconds then release**, Show last
   launched app, quitting and crash return. Keep the five-second Steam escape available.
5. In Bluetooth, refresh/discover a spare controller/headset, pair a no-PIN device,
   connect, refresh status/battery and reconnect. Cancel Forget before confirming on
   a spare device. Keep built-in controls available. Verify actual headphone sound;
   BlueZ connection success alone does not establish audio routing.
6. Inspect Storage, review cleanup, cancel with B, then review again before deleting
   recognised artwork. Confirm authentication/favourites/captures remain. Inspect
   Bazzite deployments and compare with its updater; absent cached metadata must not
   be shown as up to date. OS installation remains in Bazzite's updater.
7. Update through NexusOS's own Gaming Mode and leave the new UI running at least
   twenty seconds. Confirm NexusOS stays open instead of falling back to Steam.
   Check `nexusos-recovery status` and the previous copy; test Steam/Desktop escape.
   Exercise deliberately failed startup only in an isolated installation. Export
   sanitised diagnostics and mark any visible streaming pause for comparison.

### Risks and rollback

No original Ally battery saving, best-quality result, faster connection or measured
presentation gain is claimed. Adaptive and local Steam focus are experimental. Local
window tracking is not process lifetime and does not cover native Wayland games;
NexusOS launched inside Steam Gaming Mode and Flatpak do not enable local Steam
launch here. Bluetooth PIN/adapter controls, full system-update progress, advanced
controller calibration and remaining roadmap capabilities continue in later increments.

Use **Settings → Updates → Choose another build → v0.3.6**, or close NexusOS and run
`~/.local/bin/nexusos-recovery previous` / `restore-previous` for the retained copy.
Restore Manual power and disable experimental Steam independently when narrowing a
regression. Retention requires hard-link support; failed updates preserve the current
image. Startup acknowledgement proves basic UI responsiveness, not successful streaming.
Checksums detect corruption; independently trusted signed releases remain planned.

## 0.3.6 — 2026-12-04

Add **passive battery discharge measurements** to Settings → System, providing a
measurement baseline for future efficiency work. [Use and limits](docs/BATTERY_MEASUREMENTS.md).

- Show fresh discharge sensor W, reported remaining energy and a bounded 13-reading,
  time-weighted recent mean/range. Reuse the existing platform polling worker.
- Estimate remaining use only after at least 60 seconds of stable, known unplugged
  discharge with usable reported energy. Variable draw, missing evidence, charging
  and stale telemetry withhold estimates. Never substitute percentage/design capacity.
- Reset the observation on stream/power/display/audio/sleep transitions. Controller
  Reset battery measurement clears only measurement history; no hardware tuning.
- Keep all new measurements in local bounded memory, outside saved comparisons and
  exported reports. No new dependency, worker, timer, privilege or setting is added.

### Test on the ROG Ally

1. Unplug, keep workload/brightness/refresh/audio steady and open Settings → System.
   After at least 70 seconds check sample progress, discharge W and recent range.
   Supported energy sensors should also allow an explicitly estimated remaining-use value.
2. During streaming, use Guide → Home → Settings → System **without disconnecting**.
   Disconnecting changes workload and resets the measurement window.
3. Plug in: the next reading must hide remaining-use estimates and not label charging
   watts as discharge. Unplug and allow a new window. Reset using the controller;
   also check brightness/power/volume changes and suspend/resume clear old estimates.
4. Variable draw or unsupported energy/AC readings may correctly prevent estimates.
   Confirm normal home/hotspot Remote Play, Cloud Gaming, guide and controls remain usable.
   Record actual Wh/percentage loss and elapsed time separately for future comparisons.

### Risks and rollback

These are sensor observations and conservative estimates, not verified remaining
battery runtime, automatic tuning or measured battery savings. Kernel readings may
be cached/averaged; external setting changes are not all observable. Original Ally
sensor support and accuracy await hardware tests. APU TDP is not total device draw.
New measurements are not persisted or uploaded and saved formats remain unchanged.
Roll back with Settings → Updates → Choose another build → v0.3.5.

## 0.3.5 — 2026-12-04

Continue Phase Two with **read-only saved observation comparisons**.
[Use, guards and measurement limits](docs/OBSERVATION_COMPARISONS.md).

- Select a saved record as baseline, open another and explicitly confirm matching
  external test conditions before viewing numerical differences. Compare telemetry
  or either requested setup; Back/B returns through the review to the original row.
- Require matching source, stable known power, stable equal decoded size and requested
  frame rate. Refuse duration ratios over two times or cadence differences over 25%.
  Use deterministic integer bounds and preserve unavailable measurements.
- Normalise NACK/incomplete/decoder-drop/error counts per observed minute. Show decoded
  and mailbox-publication rates separately from requested quality, plus stale sampled
  windows and AU-release window maxima. No displayed FPS, input latency, power or
  causal improvement is invented; no automatic winner or tuning change is offered.
- Keep selection/confirmation in memory. History edits clear selection; revision and
  exact-content checks reject stale results even after identical replacement/reselection.
  Pin/compare/clear selection do not write files or upload data. Saved formats stay unchanged.
- Stabilise saved-row focus when baseline controls appear/disappear. Reuse the existing
  modal's controller/input/auth/suspend/active-stream guards and cached bounded readouts.
  No dependency, worker, timer, network probe or report field is added.

### Test on the ROG Ally

1. Confirm normal home/hotspot Remote Play, Cloud Gaming, controls and suspend/reconnect
   with advice disabled. Existing settings should behave as before.
2. Enable advice and save two 40–60-second observations after disconnecting. Keep the
   device, game scene, network, power, brightness, refresh and audio conditions matched.
   Use a small manually selected setup change if desired; save both runs before selection.
3. Open the first saved record → Use this record as comparison baseline. Open the
   other → Compare with selected baseline. Verify numbers remain hidden until you
   confirm matching conditions. Check differences, baseline setup and comparison setup.
4. Withdraw confirmation and verify numerical differences hide. B should first return
   to the saved review, then the original row. Test Clear comparison baseline and check
   focus remains usable. Current tuning, profiles, sign-in and reporting consent stay unchanged.
5. Try an incompatible source/power/decoded-size pair if available: an explanation
   should replace numerical results, with no confirmation bypass. Saving/deleting
   history clears selection. Restart retains records but clears the selected baseline.
   Keep full marked stutter diagnostics for problems; do not force a network fault.

### Risks and rollback

This is sampled observational evidence, not controlled calibration, statistical
significance, automatic optimisation or proof of a better setup. NexusOS cannot
verify the same game/network/device/brightness/refresh/audio conditions; confirmation
is your affirmation. Stable AC/battery does not identify a network or measure watts.
Rates are not displayed FPS or input latency, and window maxima are not percentiles.
No original Ally smoothness, latency or battery gain is claimed.

Selection lasts only for this app run and is cleared by successful history edits.
The eight saved records and ten-minute segment cap remain unchanged. Existing adviser
Undo and Previous setup are independent. Build rollback is Settings → Updates → Choose
another build → v0.3.4; settings/history formats are unchanged. Automatic trial evaluation,
learned network profiles and comparative hardware calibration remain planned.

## 0.3.4 — 2026-12-04

Strengthen Phase Two adviser acceptance before future automatic optimisation trials.
[Use and limits](docs/NEXUS_INTELLIGENCE.md).

- Require both 30 fresh observations and 30 real elapsed seconds. Bound evidence
  counters even with accepted 750 ms sampling. Cooldown requires 60 fresh windows
  and 60 uninterrupted seconds, then a separate full observation; interruptions reset it.
- Retract completed advice after later stale video, lost connection/media evidence
  or decoder queue/error evidence.
  New launch, suspend and authentication loss discard unconfirmed advice without
  changing selected tuning or accepted undo. Invalid clocks cannot reuse old evidence.
- Save validated current stream/render requests to the shared Previous setup slot
  when accepting different supported advice. Selected settings and backup persist
  together before applying; rollback remains available after restarting NexusOS.
- Stage Apply/Undo state and reuse the existing save/recheck/publish transaction.
  Failed writes keep current tuning and the recommendation/undo action. Concurrent
  manual changes, a connection starting during persistence, active streams, console
  wake, pending recovery and open profile/
  history reviews cannot be overwritten. Undo retains current saved-profile metadata.
- Keep advice opt-in and manually accepted. No worker, probe, timer, dependency,
  settings schema or public report field is added. No automatic trials or learning
  are introduced; original Ally performance/battery improvements remain unmeasured.

### Test on the ROG Ally

1. With advice disabled, confirm normal home/hotspot Remote Play, Cloud Gaming,
   controller input, guide and suspend/reconnect behaviour.
2. Enable advice and allow at least 35 seconds of fresh playback. A no-change result
   is valid. Advice must never apply during play. Note your current setup before
   accepting a recommendation after disconnecting.
3. When advice is available, Apply explicitly and check Session profiles → Previous
   setup contains the before-change requests. Applying replaces this shared slot's
   older backup; keep a separate saved setup if that older configuration is needed.
4. Before restarting, optionally test Undo restoring original tuning. In either
   case restart NexusOS and verify Previous setup remains reviewable/applicable.
   Authentication, controls, power limits, other saved profiles and reporting consent
   should remain. Manual tuning edits should suppress stale Apply/Undo.
5. Confirm pending console wake/recovery blocks advice changes, and new connections,
   suspend or sign-in recovery do not reuse an earlier recommendation. A later video
   stall/decoder issue may retract advice; retain full marked diagnostics for faults.
   Dismissed/accepted advice needs a fresh 60-second cooldown plus a new observation.

### Risks and rollback

Previous setup is shared with manual/profile-prompt applications and retains only
one prior different stream/render setup. It is not a full settings/account/system
backup or a permanent per-feature history. Session-only Undo still requires unchanged
selected tuning; after restart use the normal Previous setup review. Restore may
require a restart if decoder/presentation choices differ.

Longer actual timing gates can delay or suppress advice previously produced by fast
samples. Retraction is conservative and does not diagnose a visible stutter's cause.
Automatic tuning, trial comparisons, learned network profiles and calibration remain
planned. Disable advice to stop observations; accepted settings and saved profiles
remain. Build rollback is Settings → Updates → Choose another build → v0.3.3.
The existing settings/profile format is unchanged.

## 0.3.3 — 2026-12-04

Continue Phase Two with an explicitly saved **local observation history**.
[Setup, measurement boundaries and storage](docs/OBSERVATION_HISTORY.md).

- Reuse the existing diagnostics gate while Nexus Intelligence advice is enabled.
  Accumulate fixed-size telemetry in memory, requiring at least 30 fresh sampled
  windows and 30 seconds before offering a completed segment after disconnecting.
- Review observed decoded size/rates, mailbox-publication rate, recovery/decoder
  counters and sampled AU-release gaps separately from typed setup requests.
  Retain stale windows; label mixed/unavailable power and decoded-size changes.
  These are not displayed FPS, visible-stutter counts, measured watts or quality scores.
- Explicitly Save up to eight records in a separate local file. Bound each segment
  to ten minutes and input to 64 KiB. Validate schema/requests; keep unreadable files
  untouched until explicitly reset. Private atomic writes preserve existing records
  and the unsaved candidate on failure. No disk writes during streaming/recovery.
- Add controller-accessible telemetry/request review, safe initial Back focus,
  B return, single deletion and a separate Delete all confirmation. Saving/deleting
  history leaves current settings, profiles, authentication and reports unchanged.
- Add no worker, probe, timer, dependency or public-report field. No game/account/
  console/network identifiers are saved. Disabling/resetting advice clears unsaved
  collection while explicitly saved records remain available.
- Make a decoder-reset test wait for mailbox publication rather than decoder entry,
  removing an observed test race without changing the playback implementation.

### Test on the ROG Ally

1. With advice off, confirm normal local/hotspot Remote Play, Cloud Gaming, controls
   and reconnect/suspend recovery. No new history should be collected or saved.
2. Enable advice, play for at least 35 seconds, disconnect, then open Settings →
   Nexus Intelligence → Review latest observation. Compare telemetry and setup
   requests with the selector; B should return to the same row without saving.
3. Reopen, Save reviewed observation locally, restart NexusOS and verify it remains.
   Save another setup under matched game/network/power/refresh conditions. Check
   received decoded size separately from requested resolution and FSR output.
4. Test stale-video observations and setup/source/reconnect boundaries. A segment
   needs 30 fresh windows and 30 seconds; missing/short evidence should not fabricate
   a completed observation. Power changes should be labelled mixed/unavailable.
5. Test single Delete, cancel Delete all, then confirm Delete all. Check controller
   focus and verify profiles, tuning and sign-in remain. Keep full marked stutter
   diagnostics for faults; this notebook is not a replacement for incident reports.

### Risks and rollback

This is sampled segment history, not controlled calibration or automatic learning.
Only the final qualifying continuous segment is offered; gaps, counter resets or
source/setup changes discard the earlier unsaved segment. At most its first ten
minutes are sampled. Long-session events outside that segment are not represented.
No actual display cadence, end-to-end latency or battery savings are measured here.

Save is explicit, history stays on-device and older records are evicted after eight
saves. Disable advice to stop collection; Review delete all removes saved records.
The separate observations.json file is not read by v0.3.2 and does not affect its
settings. Roll back through Settings → Updates → Choose another build → v0.3.2.
Automatic tuning, learned network profiles and comparative calibration remain planned.

## 0.3.2 — 2026-12-04

Continue Phase Two with optional **source/power profile prompts** before fresh
native connections. [Setup and limits](docs/PROFILE_MATCHING.md).

- Remember a saved setup for Remote Play or Cloud Gaming on AC/battery. Bindings
  contain only fixed slot/context values, with no network/account identifiers.
- Ask before applying a different remembered setup to a fresh dashboard launch,
  including Wake and connect. Cancel/B preserves the original view/selection without
  waking or connecting; Use current is a per-launch override. A controller-accessible
  selector switches saved/current readouts without a label-only scrolling trap.
  Prompts default off.
- Apply saved commits Previous setup and selected requests before launching once.
  Recheck power, settings, authentication, pending recovery and storage. Discard
  unconfirmed launch intents on authentication loss or suspend. Unknown
  power, no binding, an empty profile or matching values keep the original flow.
- Keep restart-required decoder/presentation changes out of Apply-and-connect and
  preserve existing reconnect/suspend recovery settings. No automatic restart,
  new network probes, background workers or public report fields are added.
- Preserve adviser observations/undo when only matching metadata changes. Defer
  background focus restoration until the modal has released the page.

### Test on the ROG Ally

1. With prompts off, confirm normal home/hotspot Remote Play, Cloud Gaming, Wake
   and connect, guide controls and recovery. Existing settings should behave as before.
2. Save a profile with a different bitrate ceiling, keeping decoder/zero-copy/
   presentation unchanged. In its review choose Remember for the appropriate source
   and AC/battery context, then enable Ask about remembered profiles before connecting.
3. Launch from the dashboard. Test Cancel and B returning to the same view/selection
   with no wake/connect, then Use current preserving your tuning. Test Apply saved
   committing the intended requests and Previous setup before connecting once.
4. Test Cloud Gaming and console wake separately. A matching setup should connect
   directly. Unplug/plug while a prompt is open, wait for the existing power reading
   to update, and verify the old context cannot be applied. Unknown power keeps the
   current connection flow; Session profiles explains the available reading.
5. Try a profile requiring a presentation/decoder restart: Apply-and-connect should
   be unavailable with manual-restart guidance. Confirm reconnect and suspend/resume
   do not introduce prompts mid-session. Mark/export any visible stutter. No measured
   original Ally battery, startup-time or smoothness gain is claimed.

### Risks and rollback

Contexts represent source and the latest available power reading, not Wi-Fi identity
or learned quality. Readings can lag a cable change by the existing sampling cadence.
Keep a separate context only when it matches your intent, and use current settings
when it does not. All profile applications remain explicit. Service, decoder and
presentation capability limits still apply.

Disable prompts or clear a remembered context to use manual selection; current
settings and saved setups remain. Review/apply Previous setup to undo a profile
selection, restarting where required. Build rollback remains in Settings → Updates
→ Choose another build (v0.3.1). Back up settings.json before downgrading because
older builds can discard unknown preference fields when saving. Authentication is
stored separately. Automatic tuning, learned network profiles and comparative
hardware calibration remain planned.

## 0.3.1 — 2026-12-03

Continue Phase Two with **manual local session profiles**, independent of optional
Nexus Intelligence advice. See [SESSION_PROFILES.md](docs/SESSION_PROFILES.md).

- Add fixed Home Wi-Fi, Mobile hotspot, Cloud Gaming and Battery setup slots with
  reviewed Save/Replace/Apply/Delete actions. Store stream/render requests locally;
  no network names, account identifiers or automatic associations are recorded.
- Save Previous setup atomically with a different profile selection, allowing a
  reviewed rollback after restarting NexusOS. Matching requests do not erase that
  backup; profile deletion does not change current streaming requests.
- Preserve unrelated controls, authentication, reporting consent and power limits.
  Refuse operations during streaming/pending recovery and reject stale reviews.
  Handle failed writes and concurrent edits before publishing profile changes.
- Keep profile values fixed-size and typed, ignore invalid slots without resetting
  other settings, and cache review summaries. No worker, probe or upload is added.
- Preserve adviser recommendations and undo when only saved-profile metadata changes;
  do not refresh streaming configuration for Save/Delete.
- Make B return from a profile review to its selected row and keep initial review
  focus on the safe Back action. Keep list/review scroll positions separate and
  test D-pad access to actions below the visible area.

### Test on the ROG Ally

1. Confirm normal Remote Play on home Wi-Fi and hotspot with your existing settings.
   Disconnect, open Settings → Session profiles → Review Home Wi-Fi, and save it.
2. Select a distinct, conservative hotspot setup using Streaming controls, then save
   Mobile hotspot. Review/apply Home Wi-Fi after disconnecting and verify only the
   listed stream/render requests change. Server resolution limits still apply.
3. Restart NexusOS and review/apply Previous setup. Check the pre-apply settings are
   restored. Restart again for decoder/zero-copy/presentation/queue changes as prompted.
4. Test B / All profiles returning to the same row, D-pad scrolling down to Apply and
   Delete, replacement after review and deleting a slot without changing current
   settings. Check stale reviews cannot overwrite a new manual edit.
5. Verify sign-in, controller mappings, reporting consent, audio and system power
   settings are preserved. Battery setup is a saved configuration, not a measured
   efficiency result. Compare timing and battery under matched conditions; no Ally
   performance or battery gain is claimed.

### Risks and rollback

Profiles are manual selections for the next connection; automatic network matching,
learned outcomes, automatic tuning and comparative calibration remain planned. A
saved setup is not automatically validated as successful. Existing experiments and
hardware/service restrictions still apply; only enable them intentionally.

Previous setup is one level of persistent stream/render history, overwritten by the
next different profile application. Save extra configurations in the named slots.
Power limits, account data and unrelated settings are excluded. If a configuration
regresses, review/apply Previous setup and restart where required.

Use Settings → Updates → Choose another build / roll back for v0.3.0. Back up
settings.json first if you want to retain the new slots: older builds may discard
unknown fields when saving. Authentication is separate. Keep a previous AppImage
for manual recovery using the installation guide.

## 0.3.0 — 2026-12-03

First Phase Two increment: optional **Nexus Intelligence advice**. This is local,
deterministic observation, not a chatbot, learned network profile or automatic tuner.

- Add a controller-friendly Nexus Intelligence settings category, off by default,
  with Responsiveness, Balanced and Smoothness preferences.
- Reuse the existing diagnostic cadence for 30 fresh video observations. Duplicate
  samples, stale video, source/counter resets and long interruptions cannot accumulate
  a misleading assessment; no extra thread, probes or uploads are introduced.
- Explain conservative recommendations for sustained packet recovery, uneven media
  arrival or low-battery upscaling work. RTT alone does not trigger a change, and
  decoder queue/errors suppress network/pacing advice. No change is a valid result.
- Require explicit acceptance after disconnecting. Preserve bitrate ceilings and
  unrelated controls; stale advice cannot overwrite later manual settings. Add undo
  for the last accepted change during the current app run, with manual-edit guards.
- Persist only enable/preference controls and explicitly accepted settings. Counters,
  recommendations and undo stay in memory. Automatic tuning, learned local profiles
  and real comparative calibration remain later Phase Two work. See
  [Nexus Intelligence](docs/NEXUS_INTELLIGENCE.md).

### Test on the ROG Ally

1. With advice disabled, confirm unchanged Remote Play on home Wi-Fi and hotspot,
   controller input, guide navigation, reconnect and suspend/resume.
2. Enable Settings → Nexus Intelligence and choose a preference. Play for at least
   30 uninterrupted seconds after video appears. Check progress and review the result
   after disconnecting. A no-change recommendation is valid; do not manufacture loss.
3. If advice is offered, confirm settings stayed unchanged during play. Apply after
   disconnecting, reconnect to the same game/network and compare. Disconnect again
   and test Undo before making manual edits. Mark visible pauses and export diagnostics.
4. Change an individual setting before accepting old advice: Apply should be hidden
   or rejected. Manual changes after accepting must prevent Undo overwriting them.
   Dismiss/reset/disable, restart and check preference persistence. Disabling clears
   observations/undo but retains accepted settings; restore those explicitly if needed.
5. When unplugged with low battery, check any upscaling advice against matched
   brightness, refresh, volume and workload. No measured battery or smoothness gain
   is claimed. Network/decoder tests remain in the v0.2.0 checklist.

### Risks and rollback

The initial rules are conservative heuristics, not a root-cause diagnosis or physical
calibration. Advice is off by default and never automatically changes live settings.
An accepted adaptive-recovery/pacing recommendation enables an existing experimental
setting for the next connection; compare it independently and undo if results worsen.
Undo is session-only and is cleared by reset, disable or application exit. Later
manual edits are protected. Keep a note of your comparison settings.

Disable advice to stop observing. To restore an accepted change after restart, use
individual Streaming controls. Settings → Updates → Choose another build / roll back
can reinstall v0.2.0; authentication is retained. Keep its AppImage for manual recovery.

## 0.2.0 — 2026-12-03

Consolidated Phase One software milestone (brief sections 5–14), preserving the
working native streaming path. Hardware acceptance and unsupported capabilities are
listed in [PHASE_ONE_COMPLETION.md](docs/PHASE_ONE_COMPLETION.md); this release does
not claim measured Ally latency, smoothness or battery improvements.

- Recover GitHub report submission from rejected/expired credentials with a read-only
  sign-in check, actionable 401 guidance and safe retry/cooldown handling. Credentials
  remain local. A rejected credential must be replaced locally; it is not renewed by
  NexusOS. Existing consent, redaction, upload limits and gameplay deferral remain.
- Add independently gated RTP timestamp pacing: Ultra Low Latency, Balanced, Smooth
  and Adaptive. Bounded queues, drift/discontinuity recovery and mode/epoch retirement
  preserve reference frames. Balanced/Smooth buffering targets can fall to zero on
  stable input; these are limits rather than mandatory delays.
- Add opt-in receiver recovery and bitrate policies using measured selected-pair
  STUN RTT, RFC 3550 packet jitter and bounded recovery observations. Active packet
  deadlines remain fixed, feedback stays capped, and local rendering load alone does
  not lower bitrate. Manual ceilings cannot exceed the selected service/profile.
- Extend startup, stutter, keyframe, audio and system-load evidence. Reports retain
  concurrent possible contributors rather than assigning every gap to Wi-Fi. RTT
  expires when responses stop; unavailable sensors remain unavailable.
- Observe actual configured wgpu surface mode/capabilities through a narrow licensed
  egui-wgpu patch. Add FIFO, automatic and exact Mailbox/Immediate preferences with
  safe FIFO fallback, plus requested queue latency 1/2 after restart. UI queue and
  present-request timings are explicitly distinct from displayed video/scanout.
- Add supported refresh detection and optional matching on single-output KDE Desktop
  sessions. Only advertised modes at the current resolution can be selected. A
  separate guardian restores after an unconfirmed 15-second preview, parent failure
  or stream end. Gamescope switching remains unavailable without a safe restoration
  contract; use Bazzite's display controls there.
- Reduce hidden-stream repaint work and defer new artwork requests during visible
  gameplay. Preserve essential media/network recovery work. Verify RealtimeKit nice
  requests and restore only unchanged priorities belonging to the same thread at
  session end. Add a controller-friendly passive streaming network check.
- Audit VA-API/copy fallback, optional DMA-BUF, SDR metadata, resolution changes and
  RGB readback. Preserve the existing decoder, colour processing and native traversal
  path. Experimental policies and zero-copy remain disabled by default.

### Test on the ROG Ally

1. Start with experimental policies off. Test home Wi-Fi and the phone hotspot for
   at least 10 minutes, including loading a game, opening/closing the guide, B/back,
   reconnecting and suspend/resume. Turn off the controller connected directly to the
   Xbox if it captures gameplay input. Record startup stages and negotiated source
   resolution; 720p → 1440p describes source → FSR output, not a 1440p stream.
2. Compare pacing preferences one at a time, then adaptive network recovery/bitrate
   separately. Keep the same game, network and quality profile. Mark a visible pause,
   exit the stream and preview/export the retained report. Test GitHub sign-in and
   Submit with a valid locally stored credential; expect visible status/issue link.
3. After restarting for each choice, compare FIFO/AutoNoVsync/Mailbox/Immediate and
   latency 1/2. Record the configured mode and unsupported-mode fallback. Compare
   VA-API copy versus optional DMA-BUF separately; test colour, reconnect and game
   resolution changes. UI request FPS is not actual display FPS.
4. In KDE Desktop only, detect refresh modes with one active output, preview an
   advertised 60/120 Hz (40 Hz only if present), let the 15-second rollback expire,
   then confirm a second preview and verify restoration on stream stop/app exit.
   In Gaming Mode, compare 60/120 Hz and VRR using supported Bazzite controls.
5. Run the guide's passive network check. Compare CPU/GPU readings, available power,
   temperatures and audio underrun counts under matched brightness, volume, Wi-Fi,
   power profile and game. Record visible stutters/minute and exported p95/p99 stage
   timings. Sensor readings and synthetic tests do not establish battery savings.

### Risks and rollback

Timestamp pacing, adaptive recovery/bitrate and DMA-BUF remain independent opt-ins;
revert them first if playback regresses. Presentation preferences require restart.
Refresh switching is capability-gated and cannot restore after loss of the entire
OS/display service; simulated guardian tests do not replace a physical rollback test.
Actual compositor/display timing, end-to-end input latency, A/V drift and confirmed
retransmission success remain unavailable. No unsupported TURN relay is invented.

Keep v0.1.42 as the known-good comparison. Use Settings → Updates → Choose another
build / roll back, review v0.1.42, install and restart. If NexusOS cannot launch,
download that AppImage and run its normal `--install` flow; settings and sign-in are
retained. See [installation/recovery](docs/INSTALLATION.md). Do not share reporting
credentials or enable unattended uploads as part of testing.

## 0.1.42 — 2026-12-02

- Add a controller-settings troubleshooting tip: if Remote Play ignores handheld input,
  try turning off a controller connected directly to the Xbox. The owner's later
  all-input failure cleared with that action; no automatic console-controller changes
  or speculative input-protocol changes are introduced.
- Tag paced output with a coherent playback-mode revision as well as stream epoch.
  Reject obsolete output under the existing shared sink lock, preventing a queued
  Smooth frame from replacing newer direct output after disabling Smooth playback.
  Rapid off/on changes cannot revive a previous mode's frames. Unchanged settings
  preserve the revision and schedule; playback/stream changes rebuild a fresh cadence.
- Count these obsolete decoded-frame omissions in existing pacing eviction telemetry.
  No new timer/thread, extra hardware polling, queue growth or compressed-frame drop
  is introduced. A deterministic reproduction fails before the admission fix and passes
  afterwards. Hardware transition/reconnect acceptance and measured gains remain pending.

### Test on the ROG Ally

1. Compare with v0.1.41 using the same game, network, resolution, brightness, refresh
   rate and power settings. During moving video, switch Smooth playback off, then on;
   also try off/on quickly. Old queued video should not replace newer direct output.
   A newly enabled pacer rebuilds its existing cushion; this is not a new buffer mode.
2. With Smooth playback enabled, apply an unrelated setting and return to the stream.
   An unchanged Smooth setting should preserve the pacing revision/schedule. Reconnect
   promptly once to check that the new stream does not inherit old queued output/cadence.
3. Play on home Wi-Fi and hotspot, including loading and pause recovery. Mark visible
   stutters and Save logs promptly. Note the mode and action preceding a problem.
   Pacing evictions include obsolete mode/epoch output, not network or codec loss.
4. Check the Controller settings tip. If Remote Play ignores handheld input while an
   Xbox-connected controller is on, try turning that controller off, as restored input
   in the owner's December 2 test. This release does not change Xbox controller assignments.
5. If behaviour regresses, use Updates → Choose another build / roll back to v0.1.41,
   Download and install, then restart and confirm the running version and retained sign-in.

### Risks and rollback

Original Ally transition/reconnect timing and battery gains have not been measured.
The change deliberately discards obsolete decoded output during mode/stream transitions
and rebuilds cadence for a new context. Steady-state defaults, queue bounds and compressed
reference-frame handling are unchanged. Admission checks do not cancel work already inside
the sink, GPU or compositor; decoder-generation checks remain separate. Preserve logs
and select v0.1.41 in the build picker if necessary, or manually reinstall its
[AppImage](https://github.com/amascaro08/NexusOS/releases/tag/v0.1.41) if NexusOS cannot start.
The picker needs internet and a working app; automatic binary rollback remains planned.

## 0.1.41 — 2026-12-02

- When Smooth playback receives a replacement after its existing 200 ms idle reset,
  discard pre-pause decoded frames before rebuilding the one-frame cushion. Previously,
  a delayed pacer could release an old picture ahead of the fresh output. Count these
  evictions using the existing telemetry; free queued frame resources immediately.
  Normal cadence, buffering limit, idle threshold and compressed-frame recovery remain.
- Deterministic reproductions fail before the fix and pass afterwards, including the
  199/200 ms boundary and queued resource lifetime. Original Ally comparison is pending;
  this does not establish the cause of the reported 415 ms visible pause or measured gains.

### Test on the ROG Ally

1. Compare v0.1.41 with v0.1.40 using the same game, network, profile, brightness,
   refresh rate and power settings. Turn Smooth playback on for this comparison;
   the changed path is bypassed when it is off. Do not change several settings at once.
2. Play on home Wi-Fi and the hotspot, including game loading and recovery after a
   visible pause. Note whether the first recovered picture seems old before fresh
   movement resumes. This fix only affects queued decoded output after the existing
   200 ms idle reset; ordinary steady playback should behave as before.
3. Mark any perceived stutter and Save logs soon afterwards. Record whether audio and
   controls continued and whether Smooth playback was on. Pacer evictions now include
   obsolete pre-pause decoded frames; they are not compressed-frame or network loss.
   The reported 415 ms input maximum is a retained window observation, not current latency.
4. Recheck A in the Xbox dashboard and GTA VI, plus Cloud Gaming as a control. v0.1.41
   includes the v0.1.40 guide-policy fix and input diagnostics, without another input-path
   change. If A still fails, Save logs with the guide closed while the failure is active.
5. Test Updates → Choose another build / roll back to v0.1.40 if needed. Confirm the
   selected version before Download and install; restart and check the running version.
   Settings/sign-in are preserved. Keep v0.1.40 available for a matched comparison.

### Risks and rollback

Hardware timing, stutter frequency and battery gains have not been measured. The fix
may omit more decoded pictures when the pacer resumes after a long interruption;
this is deliberate latest-output recovery, not compressed reference-frame discarding.
The idle threshold, normal pacing estimate, queue limit and quality/power defaults
remain unchanged. If recovery or normal playback regresses, Save logs and choose
v0.1.40 in Updates, or manually reinstall its
[AppImage](https://github.com/amascaro08/NexusOS/releases/tag/v0.1.40) if NexusOS cannot start.
The picker requires internet and a working app; automatic binary rollback remains planned.

## 0.1.40 — 2026-12-01

- Add Updates → Choose another build / roll back. Review a published stable AppImage
  release, then explicitly download/install that exact version through the existing
  SHA-256 and atomic replacement path. Require matching official repository/tag assets;
  reject changed versions, drafts, prereleases and missing checksums. Startup checks
  do not overwrite the selection or automatically reinstall the latest build.
- Fix a reproduced stale Guide+A suppression latch when guide-button policy changes;
  identical settings preserve held-chord suppression. Hardware incident confirmation
  remains pending.
- Add controller-source and input-path diagnostics: active/focused/detected state,
  sample/button-sample counts, aggregate physical/filtered/queued A counts, channel/handshake
  readiness and accepted/rejected transport enqueues. These are local observations, not Xbox acknowledgements. The reported Remote
  Play A-button incident is not yet reproduced; Cloud Gaming A works for the owner.
- Keep the structured report within its existing 32 KB cap. If required, omit older
  setup attempts with an omission count while preserving stutter samples/events, latest
  attempt and input diagnostics. Separate local setup history retains all four attempts.
  Remove duplicate structured-report output from Save logs.
- Retain connection setup observations for the latest four attempts, including cleanup,
  session creation, provisioning/traversal preparation, local description/candidates,
  SDP answer, successful candidate exchange and peer-path confirmation. Preserve
  failure/retry/stop outcomes without inventing successful stages. Ignore late timing
  updates from older attempts. Fixed fields contain no account or network identifiers.
- Show the latest observed setup milestone in Detailed stats and include the complete
  bounded history in Save logs and structured stutter reports. Clear old flow history
  on a new launch, including authentication failures before a connection attempt.
- This is diagnostic work: clocks start at each orchestrator attempt, excluding earlier
  authentication and inter-attempt retry delays. Milestones are cumulative observations,
  not isolated service latency or first-video/display timing. Connection policy, timeouts,
  pacing, bitrate, quality, power settings and authentication remain unchanged.

### Test on the ROG Ally

1. Open Settings → Updates → Choose another build / roll back. Review v0.1.38 and
   confirm that selecting it does not install it. If you choose to roll back, Download
   and install, then Restart NexusOS; verify the running version and retained sign-in.
   Use that older build's normal update check to return to the latest published version.
2. Test controller input in the Xbox dashboard and a Remote Play game, then Cloud Gaming.
   Open/close the guide, return from Settings and reconnect. If Remote Play controls fail,
   Save logs while failure is active if possible and note whether Cloud Gaming still works.
   Detailed stats separates sampling/focus from handshake/flush readiness and queue results.
   With the guide closed, compare physical/filtered/queued A counts while holding A briefly;
   the guide intentionally blocks forwarding. Check that A works after changing guide policy.
3. Compare with v0.1.39 using the same console, game and settings. Connect once on home
   Wi-Fi and once through the phone hotspot. Note wall-clock time from launch to the
   first Xbox picture and whether playback stays connected through game loading.
4. Open Detailed stats: the latest setup milestone should eventually show peer path
   confirmed after connection. This does not claim that the Xbox picture is displayed.
   Save logs after a slow connection; check “Connection setup history (not first picture)”.
   Keep the export even if setup fails, so reached stages and retries can be compared.
5. Disconnect and export again: history should remain. Start another session: old flow
   history should clear. If practical, test one failed connection and reconnect normally;
   a failed attempt must not claim peer confirmation. Do not alter your router for this test.
6. Recheck Preview → Submit feedback after streaming. If a visible picture pause occurs,
   mark it and Save logs promptly; note whether audio/input continued. Attach the export
   if upload fails, keeping credentials private. Compare battery only under matched settings.

### Risks and rollback

The build picker requires internet access and a working app; it is not offline recovery
or automatic binary rollback. Older builds share settings/authentication. Same-release
SHA-256 detects corruption, not independent cryptographic authenticity.
These observations exclude pre-attempt authentication, retry delays and first media/display
latency; missing stages are unavailable, not zero-duration successes. Cleanup is best effort
and the provisioning milestone includes traversal preparation. Latest four attempts are
retained; older counts remain visible. Hardware startup/stutter/power improvements are not
claimed. If playback or diagnostics regress, export logs and reinstall the
[v0.1.39 AppImage](https://github.com/amascaro08/NexusOS/releases/tag/v0.1.39) using the normal
installer, preserving settings/authentication. Automatic binary rollback remains planned.

## 0.1.39 — 2026-12-01

- Add observation-only nominal RTP-clock mapping at accepted mailbox publication.
  Handle timestamp wrap, reordered/repeated timestamps and inputs, missing metadata,
  decoder generation, idle gaps and confirmed discontinuities with bounded state.
  Periodic rebasing preserves nominal time; large phase offsets reset the diagnostic
  reference. Publication phase includes network/decoder/pacer/scheduling effects and
  is not latency, actual display timing or proof of source-clock drift.
- Show startup request, latest decoded frame size, reported size and local upscale
  output separately. Prefer measured decoded size in the compact HUD when available.
  Clarify that the Remote Play 1080p option is a ceiling; lower profiles stay lower
  and the service may send less. FSR output does not add native source detail.
- Label input-gap maxima as retained approximately five-second window observations,
  with a separate latest input-window maximum in Detailed stats. Preserve phase/step
  maxima and clock events in local diagnostics and bounded opt-in reports.
- Make manual stutter submission respond immediately, show upload status beside Submit,
  and queue the exact previewed report. Explain missing reports, blocked/previous attempts
  and unavailable workers. Preserve duplicate-attempt guards and gameplay upload deferral.
  Save logs now includes the bounded structured report without requiring GitHub setup.
- Active pacing, quality, bitrate, traversal and power defaults remain unchanged.
  This prepares future timestamp pacing; it does not enable new playback scheduling.

### Test on the ROG Ally

1. Compare with v0.1.38 using the same game/network, resolution profile, brightness,
   refresh rate and power settings. Play on home Wi-Fi and the phone hotspot, including
   game loading. Record time to first Xbox picture and whether playback remains sustained.
2. Check Detailed stats: startup resolution request, latest decoded size and local
   output should be distinct. A reported 720p → 1440p FSR is local upscaling. For the
   internal 1080p display, compare a 1080p output target/Balanced profile separately;
   it requests 1080p but cannot guarantee the service sends it. Do not change settings
   during a stutter comparison; reconnect when testing a different request profile.
3. Test Smooth playback off and on. Reconnect once and optionally suspend/resume.
   Nominal clock resets are observations, not new buffers/delays or proven failures.
   No additional timing/settings changes should be felt from the clock model itself.
4. If the picture pauses, mark the perceived stutter and Save logs soon afterwards
   from Settings → About & diagnostics. Note whether audio/input continued. Input max
   retains the last published ~5-second window; it is not current latency. Preserve
   the export for the observed local ~415 ms event if still available.

5. After disconnecting, open Preview stutter report, then Submit saved stutter report.
   Check the immediate toast and Upload status directly below the button. Expect either
   an issue link or an actionable setup/error message; do not repeatedly submit an
   uncertain prior attempt. Save logs should contain “Structured stutter report (local)”
   even without GitHub credentials. Keep tokens private and attach the export if needed.

### Risks and rollback

The RTP model uses the native H.264 path's nominal 90 kHz rate and a local observed
origin. It does not use RTCP sender-clock synchronization or compensate clock drift;
phase resets can reflect multiple pipeline causes. Cached/window values can outlive
an event. Startup request is a local launch snapshot, not service acknowledgement.
Original Ally timing/power and the remaining startup/quality gaps still need validation.
If behaviour regresses, exit and reinstall the [v0.1.38 AppImage](https://github.com/amascaro08/NexusOS/releases/tag/v0.1.38)
using the normal installer after exporting diagnostics. Keep settings/authentication;
automatic binary rollback remains planned.

## 0.1.38 — 2026-12-01

- Reject verified old-generation video at mailbox publication/acquisition and queued
  GPU preparation boundaries after decoder reset. Rejected publication does not wake
  the UI; skipped stale GPU callbacks do not count as GPU failures or trigger CPU fallback.
  Unknown source identity retains the existing recovery behaviour.
- Measure new mailbox acquisitions independently of redraws, unread frame overwrites,
  clear-discarded unread frames, entry-ready-to-reader handoff and CPU GPU preparation time.
  Use the triple buffer's atomic unread result for overwrite counts. Diagnostics and
  bounded opt-in reports show the new stages/counters; actual queue submission and
  compositor/display feedback remain unavailable.
- Keep publication at one Hz and bounded logs/channels, with no new timer/thread or
  GPU readback. Existing pacing, bitrate, decoding quality and power defaults remain.

### Test on the ROG Ally

1. Compare with v0.1.37 on the same game/network and matched brightness, refresh rate,
   power profile and Smooth playback setting. Play ten minutes; check video, colours,
   audio, input and guide return. Expected benefit: clearer diagnosis and rejection of
   known stale output after reset, not a measured smoothness/battery increase.
2. Disconnect/reconnect several times, including during game loading. Confirm the new
   Xbox picture appears, the old picture does not remain, and no unexpected CPU fallback
   or repeated Wi-Fi authorization prompt appears. Repeat through the phone hotspot.
3. Test Smooth playback off and on, then suspend/resume if convenient. Open the guide,
   return Home briefly and return to the stream. Overwrites while the view is hidden
   are normal latest-frame behaviour, not automatically network loss or display stutter.
4. Inspect Detailed stats if useful: mailbox acquisition rate, handoff, overwrites,
   stale rejection and GPU preparation CPU time are separate. Mark perceived stutters,
   then use Settings → About & diagnostics → Save logs after a problem. Note whether
   audio/input continued and whether reconnect completed.

### Risks and rollback

Generation checks cover verified native source metadata at these boundaries. Unknown
metadata keeps the existing flush/clear fallback; already submitted GPU/compositor work
cannot be cancelled by this guard. CPU preparation time is not GPU execution or display
latency. Original Ally/VA-API, suspend and hotspot acceptance remain pending.
If playback regresses, exit and reinstall the [v0.1.37 AppImage](https://github.com/amascaro08/NexusOS/releases/tag/v0.1.37)
using the normal installer after exporting diagnostics. Preserve settings/authentication;
automatic known-good AppImage retention/rollback remains planned.

## 0.1.37 — 2026-12-01

- Preserve admitted input identity through native FFmpeg/VideoToolbox decoding,
  fallback, the existing pacer and mailbox. FFmpeg uses supported opaque metadata
  without rewriting PTS/DTS; delayed/reordered output uses its matching input times.
  Bounded metadata eviction or unsupported association stays Unknown and never drops video.
- Add mapped/unknown output counts and latest RTP/generation/input IDs to diagnostics
  and the existing bounded opt-in report. No new polling, threads, network traffic or
  per-packet bookkeeping allocation in the FFmpeg path. Pacing/quality defaults are unchanged.
- Require version-specific Ally testing and rollback instructions in release automation.
  This is a prerequisite for future timestamp pacing, not a measured stutter/battery fix.

### Test on the ROG Ally

1. Compare with v0.1.36 using the same game, network, brightness, refresh rate and power
   profile. Play on home Wi-Fi for ten minutes, load a game and open/close the guide.
   Confirm video, audio, controls and colour remain normal.
2. Repeat on the phone hotspot, including the game-loading transition that stalled.
   Record time to first Xbox picture, any disconnect, and whether reconnect completes.
3. Test Smooth playback off, then on. In the HUD's Detailed stats, mapped decoded output
   should normally grow on the supported native path; inspect latest decoded/mailbox
   IDs. Unknown means no verified metadata match, not necessarily a broken stream.
4. Disconnect/reconnect once, then test suspend/resume if convenient. Confirm a fresh
   picture appears and no old picture remains. Note any repeated Wi-Fi password prompt.
5. Mark a perceived stutter with the configured shortcut. Use Settings → About &
   diagnostics → Save logs after a problem; note whether audio/input continued and
   keep the previous-release comparison. Do not send Xbox tokens or Wi-Fi passwords.

### Risks and rollback

Decoder metadata and corrected delayed-frame timing need original Ally/VA-API validation;
unit/software decoder results do not establish hardware performance. Display timing remains
unavailable. Source identity is intentionally absent for arbitrary byte-stream parser mode
and missing/evicted metadata. No numerical power, latency or smoothness gain is claimed.
If playback regresses, exit NexusOS and reinstall the [v0.1.36 AppImage](https://github.com/amascaro08/NexusOS/releases/tag/v0.1.36)
using the normal installer; preserve settings/authentication and export logs first.
Known-good binary retention/automatic AppImage rollback is still planned.

## 0.1.36 — 2026-12-01

- Independently measure decoder callbacks, optional pacer releases and mailbox
  publication with bounded, non-blocking telemetry and fractional-millisecond
  interval statistics. Expose stopped-stage silence, telemetry omissions and pacer
  evictions in diagnostics; include compact numeric evidence in opt-in stutter reports.
- Reconcile the roadmap with the complete evolution brief and correct stale
  architecture, bitrate, helper and hotspot documentation. Streaming defaults remain
  unchanged. Displayed FPS and compositor timing remain unavailable; original Ally
  performance/battery validation is pending.

## [0.1.35] - 2026-12-01

### Fixed
- Drain expired frames before refusing new timestamps from a full video jitter queue.
  A lossy burst could otherwise leave all 32 slots occupied forever while RTP kept
  arriving, blocking every fresh keyframe and eventually triggering a reconnect.
  The queue/hold bounds are unchanged, and a late fragment can still complete an
  existing frame before its expiry is considered.
- Update the native WebRTC/RTC stack from 0.21.1 to 0.21.2, including triggered
  checks for late-opening NAT paths and interoperability with older nomination
  requests. Public-agent regressions reproduce both faults on 0.21.1 and pass on
  0.21.2; invalid credentials remain rejected. This also includes the upstream
  DTLS/SCTP/packet-handling patch fixes. Playback remains native.
- Check Wi-Fi tuning authorization without user interaction before invoking the
  privileged helper. Missing permission skips automatic tuning, rather than asking
  for a desktop password on every stream/reconnect. Permission checks and helper
  execution have three-second deadlines. The check uses the helper's real path;
  optional one-time setup also accepts Bazzite's canonical /var/usrlocal helper path.

The owner confirmed Edge and then native v0.1.34 connecting through the same Ally
hotspot. Native startup was slow, followed by a video stall and an unsuccessful
reconnect. The latest export shows incoming RTP continuing while video assembly
and decoder input stop; the supervisor then closes the peer after ten seconds.
The full-queue bug is reproducible and consistent with that stage, but the older
export does not record queue occupancy and cannot prove it was the incident's
cause. Physical v0.1.35 latency/stability and password-prompt acceptance are pending.

## [0.1.34] - 2026-12-01

### Fixed
- Remote Play requests can renew a rejected xHome login and replay the rejected
  request once. Concurrent renewals share a refresh-token lock and reuse a newer
  saved bundle. A second rejection stops with sign-in guidance instead of spending
  the media/network retry budget on the same credentials. Renewal failures retain
  the saved login; cloud offering selection and non-401 responses are unchanged.
- Existing session requests retain their regional host during token recovery;
  the /connect step retains its Passport transfer token. Transfer-token acquisition
  shares the renewal lock, avoiding concurrent refresh-token rotation.
- Wi-Fi switching selects saved profiles from the current adapter’s available
  connections, avoiding an incompatible same-SSID profile bound to another interface.
  A new password replaces only a compatible profile and preserves other adapters’
  profiles. Invalid short passwords are rejected before changing saved profiles.
- Wi-Fi switching tracks the requested NetworkManager ActiveConnection, rather than
  interpreting the departing connection's adapter transitions as failure. Success
  requires that activation to own the adapter and match the selected SSID. A failed
  or timed-out switch no longer deletes a newly saved network profile.

- Library/console retry backoff survives the loading state of an in-flight request,
  avoiding the rapid repeated console-list requests captured in the owner’s logs.

The owner reports normal connection after a Desktop Mode reconnect, but the Optus
hotspot still reaches “console session started, but no network path was confirmed”.
The new v0.1.33 export confirms both the baseline and compatibility retry stay in
ICE Checking until timeout. This release addresses authentication recovery and
Wi-Fi profile selection/handover; a successful
hotspot stream and physical Wi-Fi switching validation remain unconfirmed.

## [0.1.33] - 2026-11-30

### Added
- A native Remote Play retry can use the current Xbox web client's ICE request
  format and all gathered address families when the first attempt cannot establish
  a peer. The first attempt and cloud path retain their existing wire format and
  family preference. This uses the existing attempt budget and adds no browser UI.
- Local diagnostics record ICE gathering/connectivity transitions and exchange
  mode without candidate addresses or credentials, helping separate path checks
  from a later peer-handshake stall.

### Fixed
- B/Escape cancels a connecting or failed stream. Controller UI input resumes in
  those states, while a connected game's B button keeps its normal behavior.
- Terminal stream failures release the peer, session keepalive, statistics polling
  and input/control timers while retaining the original error on screen. Server
  cleanup is best effort with a five-second deadline. Existing retry budgets remain.
- Failure stops host audio/video output, including a last callback racing with peer
  closure. Late progress cannot promote a failed session back to Connected, and old
  cleanup completions cannot flush a newly starting stream. Peer creation/closure
  are serialized so delayed failure cleanup cannot close a fresh peer.
- Make the sign-in cancellation test coordinate commands on its paused runtime,
  eliminating its race with an OS forwarding thread. Authentication behavior is unchanged.

This reduces unnecessary work after a failed attempt; battery-life gains have not
been measured on the Ally. Codecs, bitrate and pacing are unchanged. The owner's
v0.1.32 hotspot retest still timed out before peer confirmation; the compatibility
retry needs a fresh physical Ally/Optus test before calling that issue fixed.

## [0.1.32] - 2026-11-30

### Added
- Native Remote Play reads the session's optional traversal configuration after
  provisioning, applies validated service STUN addresses before peer creation, and
  adds advertised console IPv4/IPv6 endpoints alongside existing ICE/Teredo candidates.
  Playback remains entirely inside NexusOS's native streaming and UI pipeline.
- Configuration has a two-second total deadline and 64 KB response limit. Only
  traversal fields are retained; raw configuration/media keys and service error
  bodies are never logged or reported. Missing or malformed hints preserve the
  existing fallback. Cloud connections reset the traversal settings to baseline.

### Fixed
- A peer-connection timeout now reports that no network path was confirmed, instead
  of proceeding into Connected and then waiting through a blank first-video timeout.
  The existing 30-second peer wait per attempt and startup retry budget are unchanged. ICE failure guidance now covers
  both local and internet connections without presuming a mesh problem. Delayed
  state notifications from an older peer no longer confirm a new connection.

No browser handoff, embedded web client, invented TURN relay, bitrate/codec or pacing
change is included. Traversal work runs at session startup with no new idle polling.
The iPhone/Optus hotspot issue still needs physical Ally retesting; the owner's
successful phone/browser session does not establish which path the tethered Ally uses.

## [0.1.31] - 2026-11-30

### Added
- Separate packet assembly and ordered-release wait measurements in detailed stats,
  health logs and structured stutter reports. A complete later frame can wait behind
  an older incomplete frame; the previous total jitter wait combined these stages.
- RTP timestamp and transport-clock observations now accompany picture access units
  through the bounded decoder-input queue, paired with queue-wait/decode-call timing.
  Generation filtering and bounded diagnostic omission counters remain in force.
- Reports retain the latest assembled/recorded-input observations. Missing measurements
  in old reports remain unavailable; long reports can use compact JSON within the
  existing 32 KB payload cap without dropping bounded history.

### Fixed
- Enable native clipboard support, previously omitted from the UI framework features
  despite displaying a Paste button.
- Reporting setup checks actual session credential access instead of claiming setup
  is missing after every restart. Missing entries and locked/unavailable wallets
  have distinct messages. An explicit private local-file option reuses a token
  saved in Desktop Mode for Gaming Mode without repasting or embedding a secret.
  Linux also supports hidden terminal setup with `--configure-github-reporting`.
- Connected sessions awaiting their first frame keep a visible, counter-based status
  instead of showing a blank screen. Remote Play can request a fresh keyframe up
  to three times during startup; the existing 20-second first-video deadline and
  reconnect caps remain. Reconnect logs include numeric packet/decoder evidence.

### Clarified
- AU rate/cadence labels describe ordered releases, not packet completion or display.
  RTP identity currently ends at the decoder input call. Reordered/asynchronous decoded
  output, pacer/mailbox and actual display association remain future work.

No pacing, bitrate, quality or connection defaults changed. First-video keyframe
requests use the existing gated control-recovery path. The Optus hotspot failure
still needs device logs and retesting; Open NAT alone does not establish media delivery. The owner reported
v0.1.30 worked well; these observations extend diagnostics around that working baseline.

## [0.1.30] - 2026-11-30

### Fixed
- D-pad/arrow navigation now scrolls Home and Cloud Gaming vertically as focus moves
  between horizontal game rails. The inner rail consumed the vertical reveal request;
  it is now forwarded to the parent page while retaining horizontal rail scrolling.
- B/Escape now goes Back from game details and Settings categories. Returning from
  details restores the selected game; Search retains its query and selected result.
- Guide input stays in the guide, and Back closes only the top overlay. Hidden Search,
  Wi-Fi and dashboard controls no longer handle that input behind it. Game tile IDs
  stay tied to the title rather than its position in the catalogue.
- Wake-and-connect stops waiting after 45 seconds even while the wake worker remains
  busy. Choosing a cloud game, another console, signing out or starting another stream
  prevents an older pending wake from launching Remote Play unexpectedly.

### Added
- Visible pending-connection status and **Cancel connection** on Home and My Xbox.
  Cancellation stops automatic connection; a wake already sent can still wake the Xbox.
- Duplicate/competing wake requests are blocked while another request or stream is
  active. Console Wi-Fi guidance wraps inside its card and does not require Ethernet.

Streaming quality and connection defaults remain unchanged. Device acceptance of
controller navigation and connection cancellation remains an Ally check.

## [0.1.29] - 2026-11-30

### Improved
- Controller-friendly Settings hub with eight categories, independent scroll positions
  and Back to the hub. A two-column layout keeps categories visible at handheld sizes.
- Guide Game and Quick Settings views separate session actions from volume, brightness,
  performance and quality. Return to game remains available in both; Armoury Crate
  opens quick controls directly. Long titles wrap and stutter markers give feedback.
- Updates show download progress, checksum checking and installation stages. Installing
  and restarting wait until gameplay ends, including a guard on the restart action.
- Home, Cloud Gaming and Library empty states offer browsing, retry, network or account
  actions. Empty category/favourite filters have a clear way back to all games.
- Failed Remote Play attempts offer Network Settings and Save Diagnostics. Reporting
  status is visible in Diagnostics, with stutter thresholds beside reporting controls.

No quality presets, input cadence or connection defaults changed. Handheld acceptance
and measured battery impact remain device checks.

## [0.1.28] - 2026-11-30

### Improved
- Paused dashboard controller sampling now waits for resume/shutdown commands instead
  of waking ten times per second while streaming owns input. Active UI sampling and
  the separate 125 Hz gameplay input worker keep their existing cadence.
- The reporting worker no longer wakes every 30 seconds without eligible work. State
  changes wake it immediately; pending retries wait for the persisted hourly/daily
  or GitHub cooldown deadline. Upload caps and gameplay deferral remain enforced.
- Invalid saved report metadata blocks submission before credential access, avoiding
  repeated validation/keyring work until setup is corrected.

These remove known idle wakeups. Total device power and battery-life differences
still need measurement on the Ally.

## [0.1.27] - 2026-11-30

### Fixed
- Gaming Mode update restart now waits for app cleanup, then replaces the supervised
  process instead of spawning a child and exiting into the session's Steam fallback.
  Applies to updates initiated from this version onward; updating an older running
  version may still require reopening NexusOS once.

### Added
- Bounded stutter observations: one-Hz samples, 30-sample/16-event limits, retained
  context through three seconds after an event, configurable threshold and controller
  marker in the guide or a mapped paddle. Gaps are observations, not display timing
  or proof of a network cause; reports label supporting evidence and Unknown.
- Opt-in structured public GitHub issue reports, with controller-friendly credential
  setup and preview. A repository-scoped fine-grained token is stored in the OS
  credential store, separately from Xbox sign-in; no embedded token/plaintext fallback.
- Uploads defer until gameplay ends, persist attempt state, cap attempts at one per
  hour/three per day, respect server backoff and avoid blind duplicate retries after
  ambiguous failures. Only the latest bounded report is cached locally.
- Reports include available decoder/delivery, GPU, battery and network-quality
  measurements without game/account/network identifiers, raw logs or media.

### Improved
- Independent one-second gap windows avoid classifying an old rolling maximum as a
  new event. Decoder availability before pacing is measured separately from delivery.
- Observation reuses the UI tick and existing platform snapshots; no new sensor scans
  or gameplay upload work. Battery-life impact remains unmeasured on the Ally.
- Manual log redaction covers GitHub credentials, macOS user paths and MAC addresses.

See [reporting setup](docs/STUTTER_REPORTING.md). Device credential setup and opt-in
are required; reports are reviewed when requested, with no scheduled reviewer.

## [0.1.26] - 2026-11-30

### Fixed
- **Mesh Wi-Fi signal/band reporting:** the connected network now reflects its
  actual associated access point, even if a stronger sibling broadcasts the same
  name. Previously a stronger nearby node could appear to be the one in use.

### Added
- Connected Wi-Fi details show the current access point (BSSID), signal/frequency,
  local IPv4 addresses and gateway, with a warning for a saved NetworkManager BSSID
  lock that can prevent roaming. Router-side AiMesh bindings remain managed by ASUS.
- **Reconnect Wi-Fi** uses the saved connection and strongest visible AP known to
  NetworkManager. This explicit action briefly interrupts networking; it respects
  existing profile restrictions and does not force automatic node changes.
- Identifier-free association/address-change history in Save logs, bounded to 16
  events and sampled at most once per five seconds without extra scans or timers.
  Brief roams can be missed; these observations do not prove a streaming failure cause.
- Remote Play ICE failures give mesh-network troubleshooting guidance. The working
  connection protocol, STUN server and address-family defaults are preserved.
- ASUS mesh troubleshooting instructions for comparing downstairs/upstairs attempts.
  An upstairs attempt recovered after restarting NexusOS; the underlying cause is
  unconfirmed. This release improves diagnostics without claiming a root-cause fix.

## [0.1.25] - 2026-11-30

### Added
- Detailed streaming stats now show separate assembled access-unit and decoded-output
  rates, plus average/p50/p95/p99/max cadence for the last 256 assembly and decoder-input
  intervals. These measure pipeline stages, not actual display presentation.
- Separate decoder queue-wait and synchronous decode-call timings. A bounded telemetry
  channel keeps paired samples consistent and counts omitted samples instead of
  blocking media work. Save logs includes the new periodic health fields.

### Improved
- The disconnected streaming-input worker sleeps until a command arrives instead of
  waking 125 times per second. Connected gameplay keeps its fixed 125 Hz input cadence.
- Smooth playback's incoming decoded-frame queue is now bounded at two. If its output
  stalls, additional decoded output is omitted and counted rather than accumulating
  memory or blocking the decoder; compressed reference frames are unaffected.

### Fixed
- Streaming diagnostics distinguish decoder input FPS/submission gaps from displayed
  frames. Render-completion age is labelled as an upper-bound estimate; actual display
  FPS/timing is explicitly unavailable. Gaps alone no longer imply a Wi-Fi cause.
- Disabled RGB control waits for commands rather than waking every 50 ms. Active
  fades retain their cadence; battery-life impact still needs device measurement.
- macOS builds no longer reference the unavailable gilrs controller backend while
  checking for a Steam virtual controller.

### Documentation
- Audit of the v0.1.24 baseline and staged evolution roadmap, including a dedicated
  battery-efficiency workstream and explicit hardware validation requirements.

## [0.1.24] - 2026-11-30

### Added
- **Quick connect on Home**: a "Play on <console>" button at the top of Home starts
  Remote Play to the console you used last (or your only console) in one press — it is
  the first thing selected when Home opens. A console in standby shows "Wake & play on
  <console>" and is woken first.

## [0.1.23] - 2026-11-30

### Added
- **Wi-Fi settings** (Settings › Network › Wi-Fi): see nearby networks with signal, band
  and security, connect to a saved one, join a new one with a full on-screen keyboard
  (capitals, digits and symbols; Show/Hide), change a saved password, disconnect, forget,
  and turn Wi-Fi on or off — all with the controller, in Desktop or Gaming Mode. Uses
  NetworkManager directly; passwords go only to NetworkManager (never on a command line,
  into NexusOS's settings or its log). A connection that fails with a new password is not
  kept. WPA/WPA2/WPA3 personal and open networks are supported; enterprise (802.1X) and
  hidden networks still need Desktop Mode.

## [0.1.22] - 2026-11-30

### Fixed
- **Black screen when the NexusOS Gaming Mode session starts after a reboot** (NexusOS
  ran — menu sounds played — but gamescope showed nothing). NexusOS told gamescope to show
  its window only during its first 5 s; it now keeps those settings in place for as long
  as it runs and puts them back if they are reset (logged as "focus properties were
  reset"). In the session the window is also always created as an X11 window, which is
  what gamescope needs for this.

## [0.1.21] - 2026-11-29

### Improved — stability
- **Automatic stream recovery** (Settings › Streaming › *Reconnect automatically*, on by
  default): when the picture freezes NexusOS asks for a fresh picture after 3 s; if it
  stays frozen for 10 s, the connection drops, or a connected stream shows no video for
  20 s (grey screen), it reconnects on its own with a "Reconnecting…" screen (up to 3
  times in 5 minutes).
- **Streaming threads run at higher priority** while a stream is connected (through
  RealtimeKit, no password), so background jobs such as Steam or Flatpak updates cause
  fewer hitches.
- **Starting without internet**: when the library or console list fails to load (NexusOS
  started before Wi-Fi connected), NexusOS retries when the network comes up, then every
  5–60 s, instead of staying empty.
- **Controller in the NexusOS session**: NexusOS now reacts the moment InputPlumber
  changes its devices (a desktop NexusOS closing, a controller re-created after sleep)
  instead of checking 2, 6 and 15 s after start.
- **Faster recovery from a failed connection**: when the connection to the console or
  server fails, the attempt is retried straight away instead of after a 30 s wait. The
  log now records how long each connection step took ("connect timing").

### Added
- **Smooth playback** (Settings › Streaming, off by default): holds one frame back so
  frames are shown evenly spaced when Wi-Fi delivers them in bursts. Adds about one frame
  (17 ms at 60 fps) of delay.
- **Save logs** (Settings › About & diagnostics): one file in Downloads with a full system check and
  the recent logs, sanitised, to send when something goes wrong. Replaces "Export
  diagnostic report".

## [0.1.20] - 2026-11-29

### Improved — fewer Wi-Fi stutters
- **Wi-Fi tuning while streaming** (Settings › Streaming, on by default): NexusOS turns
  Wi-Fi power saving off when a stream starts and back on when it ends (or when NexusOS
  exits). Power saving makes the adapter doze between packets, which shows up as stutters
  and multi-second stalls. Needs a one-time `nexusos --enable-wifi-tuning` (asks for your
  password once): it installs a helper that can only switch Wi-Fi power saving on or off,
  and a polkit rule letting NexusOS run that one helper. `nexusos --disable-wifi-tuning`
  removes both. `--diagnose` shows the current state.

## [0.1.19] - 2026-11-29

### Fixed
- **No controller in the NexusOS Gaming Mode session after switching from the desktop.**
  A NexusOS closing on the desktop restores InputPlumber's Steam-only controller while the
  session's NexusOS starts, which then saw only a silent "Xbox 360 pad" and never asked
  for a usable one. In the session NexusOS now asks InputPlumber for its Xbox controller
  2, 6 and 15 s after start (no-ops when it is already there).
- InputPlumber's "Xbox One Elite 2" pad (the handheld's own controller, with paddles) is
  preferred over other Xbox-type pads from the start; any real Xbox-type pad the player
  uses can still take over.

## [0.1.18] - 2026-11-29

### Improved — smoother streaming
- **Remote Play at 1080p** (Settings › Streaming, on by default): Remote Play requests at
  most 1080p, the handheld's screen, even with a higher profile — about half the data of
  1440p, so fewer network stalls on Wi-Fi. Cloud Gaming keeps the profile's resolution.
- **Frame-gap readout** in the streaming diagnostics overlay: the longest wait between
  frames over the last ~5 s ("gap 17 ms" is smooth at 60 fps; amber above 25 ms, red
  above 45 ms — usually Wi-Fi).
- **Input sent at a steady 125 Hz** (was drifting to ~110 Hz because each send scheduled
  the next from when it ran rather than from its deadline).

## [0.1.17] - 2026-11-29

### Fixed
- **Power and volume buttons did nothing in the NexusOS Gaming Mode session.** Steam
  normally handles them. In its own session NexusOS now suspends on a short power press
  and steps the volume (5 %) on the volume keys. The devices are root-only by default:
  run `nexusos --enable-buttons` once (asks for your password).
- Quieter logs: duplicate-SRTP and mDNS warnings hidden; InputPlumber's root object is no
  longer probed as a controller.

## [0.1.16] - 2026-11-29

### Fixed
- **NexusOS Gaming Mode session: X/Y swapped and triggers dead.** Without Steam the
  controller is InputPlumber's "Xbox One Elite 2" pad, for which gilrs has no SDL
  mapping; its evdev fallback swaps X/Y (BTN_X == BTN_NORTH) and leaves the triggers as
  plain axes. For unmapped controllers X/Y are corrected and the triggers are read from
  ABS_Z/ABS_RZ.

### Added
- **Settings › Controller › Swap A and B in games** (was only in the advanced settings).

## [0.1.15] - 2026-11-29

### Fixed
- **Remote Play: no connection to the console (grey screen, no data).** The log showed
  ICE never forming a candidate pair and failing after 30 s. The WebRTC transport is back
  to the exact 0.1.3 configuration (one STUN server, gathering waited for in full); the
  0.1.13 STUN changes were the only connection-level change since Remote Play last worked.

### Added
- The log lists the kinds of ICE candidates each side offered (udp host ipv4, srflx,
  Teredo, mDNS…), never addresses, to diagnose connection failures.

## [0.1.14] - 2026-11-29

### Fixed
- **Remote Play showed a grey screen with no data (0.1.13 regression).** Offering both
  IPv4 and IPv6 candidates to the console let it choose a pair that passed connectivity
  checks but carried no media. Back to one address family (IPv4 unless *Prefer IPv6*).

## [0.1.13] - 2026-11-29

### Improved — Remote Play away from home
- Every local address family (IPv4 and IPv6) is offered to the console for Remote Play;
  before, only one family was sent, which can make out-of-home connections impossible on
  mobile/CGNAT networks that only reach home over the other one. Cloud Gaming unchanged.
- Three public STUN servers instead of one, so the public address is still found when one
  is blocked; candidate gathering waits at most 4 s.
- (Already in place: the console's Teredo candidates are expanded into direct IPv4
  candidates.)

## [0.1.12] - 2026-11-29

### Fixed
- **Controller ignored in the NexusOS Gaming Mode session.** Without Steam, gamescope
  never gives the NexusOS window input focus, and controller navigation only runs while
  the window is focused. Inside gamescope NexusOS now counts as focused.

## [0.1.11] - 2026-11-29

### Removed
- **Controller lighting.** On current Bazzite, InputPlumber owns the ROG Ally's light
  rings: it hides the controller's HID device, the kernel LED only accepts a per-zone
  brightness (`multi_max_intensity` 255), and InputPlumber offers other apps no colour
  control. NexusOS no longer touches the lights and Settings › Lighting is gone.

## [0.1.10] - 2026-11-29

### Fixed
- **InputPlumber devices were never found** ("InputPlumber reported no composite
  devices"): InputPlumber publishes `TargetDevices` as strings (`as`), NexusOS expected
  object paths (`ao`). Both are accepted now.

### Added
- Crashes (panics) are written to the NexusOS log with a backtrace, so `--diagnose`
  reports show them.
- Every settings change is logged by field name, to pin down problems that follow one.

## [0.1.9] - 2026-11-29

### Fixed
- **Black screen when NexusOS replaces Steam in Gaming Mode.** NexusOS was running, but
  gamescope (in Steam integration mode) only shows the app Steam marks as focused, and
  without Steam nothing was marked. NexusOS now sets `STEAM_GAME` on its window and
  `GAMESCOPECTRL_BASELAYER_APPID` on the root window itself, as OpenGamepadUI does —
  only in its own session, never under Steam.
- **Steam error when NexusOS hands a desktop start to Steam.** The Steam shortcut id is
  now read from Steam's `shortcuts.vdf` instead of being computed.

### Added
- **Emergency exit in the NexusOS session:** hold **View + Menu for 5 seconds** to return
  to Steam, even if the screen shows nothing.

## [0.1.8] - 2026-11-29

### Fixed
- **Lighting stuck on blue.** The Ally's kernel LED clamps every zone value to 255, so
  only a brightness (shown as blue) gets through. NexusOS now sets the colour through
  the controller's HID interface (feature reports on the ASUS N-KEY device, as Handheld
  Daemon does) and only falls back to the LED class without it. `nexusos --enable-rgb`
  also grants access to that interface if Steam's rules don't already.
- **UI still oversized in Gaming Mode.** Under gamescope the window reports a 3× scale
  factor; the UI zoom never went below 1×, so it stayed at 3×. The zoom is now relative to
  the window system's scale (0.5× there, i.e. 1.5× effective at 1080p).
- **Wrong buttons in Desktop Mode even when launched by Steam.** Steam chooses the
  controller configuration from the focused X11 window; NexusOS was a native Wayland
  window on the desktop, so Steam kept its Desktop Layout. Launched by Steam on the
  desktop, NexusOS now uses X11 (Xwayland). `NEXUSOS_WAYLAND=1` opts out.

### Added
- `--diagnose` and `--test-rgb` report and test the Ally HID lighting interface.

## [0.1.7] - 2026-11-28

### Fixed
- **Controller lighting on the ROG Ally.** Its LED driver takes one packed RGB value per
  zone (`multi_index` = `rgb rgb rgb rgb`); NexusOS wrote separate red/green/blue values,
  which the driver read as black.
- **UI too large in Gaming Mode.** The UI scale came from the monitor height (1080 px),
  but Gaming Mode can run NexusOS at a smaller internal resolution (e.g. 1280×800), so
  tabs overlapped and tiles were cut off. The scale now follows the window's real size,
  is limited by its width too, and is recomputed when the window changes.
- **Wrong buttons in Desktop Mode.** There Steam applies its *Desktop Layout* to the
  built-in controller for apps it didn't start. When NexusOS is opened from the desktop
  while Steam is running and the NexusOS Steam shortcut exists, it now asks Steam to start
  it, so Steam uses NexusOS's controller settings as in Gaming Mode. Settings ›
  Controller › *Desktop Mode: open through Steam* turns this off.

### Added
- `nexusos --diagnose`: whether Steam launched NexusOS, whether Steam is running, whether
  the shortcut exists, and every gamepad device node with whether it can be opened.

## [0.1.6] - 2026-11-28

### Added (all switchable in Settings)
- **Power limit while streaming** (Settings › System): sets the TDP through
  steamos-manager, the service Steam's Quick Access menu uses on Bazzite, and restores the
  previous limit when the stream ends or NexusOS exits. Power profiles now also work
  through steamos-manager when power-profiles-daemon is absent.
- **End the stream on sleep, reconnect on wake** (Settings › Streaming, on by default):
  NexusOS ends a running stream cleanly before the system suspends and starts it again
  once the network is back after waking.
- **Zero-copy video (experimental)** (Settings › Streaming, off by default; restart to
  apply): VA-API frames are handed to the GPU as DMA-BUFs instead of being copied through
  system memory. Falls back to the copy path automatically if the driver refuses.
- **Start NexusOS instead of Steam in Gaming Mode** (Settings › Gaming Mode): turns the
  optional NexusOS session on or off without a terminal.
- **Updates** (Settings › Updates): checks GitHub releases (at start-up, can be turned
  off), and on request downloads the new AppImage, verifies its SHA-256 against the
  release's SHA256SUMS, installs it and restarts.
- `nexusos --diagnose` reports the steamos-manager power limit, the Gaming Mode session
  state and whether self-update is available.

### Fixed
- Leftover text from the engine NexusOS is based on mentioned the Mac, the macOS Keychain
  and MetalFX; Linux builds no longer show it (MetalFX is no longer offered on Linux).

## [0.1.5] - 2026-11-28

### Fixed
- Controller lighting: the LED brightness is rewritten after every colour change (some
  multicolor LED drivers only update the hardware on a brightness write), and the first
  success or failure of each LED write is logged.

### Added
- `nexusos --test-rgb`: shows red, green and blue on the joystick rings, reads each value
  back, restores the original lighting and prints every step.

## [0.1.4] - 2026-11-28

### Fixed
- Crash on launch from Steam Gaming Mode: "Requested present mode Immediate is not in the
  list of supported present modes: [Mailbox, Fifo]". The low-latency setting now picks the
  best mode the screen supports (Immediate, else Mailbox, else Fifo).
- The InputPlumber Xbox-controller switch never ran: InputPlumber's devices were looked up
  at guessed D-Bus paths. They are now found by walking InputPlumber's object tree, and the
  log says plainly when none are found.
- Repeated D-Bus warnings in the log every 5 seconds on systems without
  power-profiles-daemon.

## [0.1.3] - 2026-11-28

### Fixed
- Wrong controls when Steam is running: NexusOS could use Steam's "Steam Virtual Gamepad",
  which carries the controller with Steam Input's remapping. Steam's virtual pad no longer
  counts as a controller: NexusOS asks InputPlumber to present an Xbox controller instead,
  never switches to the Steam pad while a real controller is connected, and moves to the
  real controller as soon as it appears.
- Not starting from Steam Gaming Mode: the launcher no longer removes Steam's overlay
  preload (Gaming Mode uses it to show the game's window) and drops the Steam runtime's
  old libraries from `LD_LIBRARY_PATH` so they can't shadow the system's.

### Added
- `~/.local/state/nexusos/launch.log`: every launch's environment (session type, display,
  Steam) and exit status, for starts that fail before NexusOS's own log opens.

## [0.1.2] - 2026-11-28

### Fixed
- Remote Play stuck on "Provisioning a cloud console", then "Timed out waiting for
  ReadyToConnect": console sessions now accept `Provisioned` directly and send the
  `/connect` step when the console asks for it, like cloud sessions. The status now says
  "Connecting to your Xbox".
- "No controller detected" on Bazzite when InputPlumber presents the Ally as a Steam Deck
  controller (readable only by Steam): NexusOS now asks InputPlumber to present an Xbox
  Elite controller while it runs and restores the original on exit.
- The controller NexusOS uses now follows the one you press; Steam's virtual gamepads no
  longer win just by being listed first.
- Janky scrolling: the dashboard copied the whole game catalogue twice per frame (~5.6 ms
  on a desktop CPU for 600 games). It now reads it in place (~0.6 ms per frame).

### Added
- `nexusos --enable-rgb` / `--disable-rgb`: one-time, password-confirmed permission for the
  Ally joystick lights on InputPlumber systems; Settings › Lighting explains it.
- `nexusos --diagnose` lists InputPlumber's virtual devices, input devices, the controllers
  NexusOS can see and the LED state.

### Changed
- Steam Gaming Mode: keep Steam Input enabled for NexusOS (previous advice was wrong for
  setups where InputPlumber presents a Steam Deck controller).

## [0.1.1] - 2026-11-28

### Fixed
- Start-up could stay on the spinning "Starting" screen forever on Bazzite: reading the
  saved sign-in from KWallet (Secret Service) blocked on a wallet create/unlock prompt that
  was hidden behind the fullscreen window, or could not be shown in Gaming Mode. NexusOS now
  checks the keyring once before its window opens, gives every keyring call a deadline, and
  falls back to a private credential file (`~/.local/share/nexusos/credentials.json`, mode
  0600) when the keyring does not answer.

## [0.1.0] - 2026-11-27

First build for real-hardware testing on the ROG Ally (Bazzite). Not yet validated on
hardware or against live Xbox services by the maintainers.

### Added
- Native Xbox Cloud Gaming and Xbox Remote Play on a shared Rust streaming engine
  (webrtc-rs, H.264 with VA-API and automatic software fallback, Opus, wgpu, AMD FSR 1.0),
  derived from OpenXCloud.
- Microsoft device-code sign-in with Xbox/XSTS/GSSV tokens stored in the system keyring.
- Xbox-style dashboard: Home (Jump back in, shortcuts, favourites), Cloud Gaming (featured,
  recently played, categories, all games), My Xbox (consoles, power state, wake & connect,
  previously used), Library (provider-based), game details, search with on-screen keyboard,
  Settings.
- NexusOS guide during play: return to game, Home while streaming, volume, brightness,
  performance profile, stream quality, diagnostics, disconnect, exit; also on the dashboard.
- ROG Ally support without an Xbox button: Command Center opens the guide, Armoury Crate
  (Guide+A chord) opens quick settings, configurable M1/M2 paddles, View+Menu chord; raw
  F-key fallback without a controller manager.
- Streaming profiles: Battery saver, Balanced, Maximum quality, Custom.
- Ambient RGB for the Ally joystick rings: static, match the selected game, match the screen.
- Platform integration: battery, Wi-Fi, brightness (logind), volume (PipeWire), power
  profiles, InputPlumber/hhd detection.
- Diagnostics overlay, sanitised diagnostic report export, rotating logs, `--diagnose`.
- AppImage with a minimal static LGPL FFmpeg; Flatpak manifest; user-local installer,
  updater and uninstaller; Steam non-Steam-game helper; optional NexusOS Gaming Mode session
  with Steam fallback, safe mode and recovery.
- CI (format, clippy, tests, licences, headless smoke test, dashboard screenshots) and a
  tag-triggered release workflow publishing AppImage, Flatpak, installer and SHA256SUMS.
