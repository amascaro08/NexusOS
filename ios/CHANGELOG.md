# NexusOS for iPhone and iPad: changes

The in-app updater shows the section for each version. Newest first.

## 0.6.13

- **TV mode with AirPlay, for real this time.** iOS 27 changed how an app asks for
  its own picture on a TV, so 0.6.12 still only mirrored your screen. NexusOS now
  asks the new way: with Screen Mirroring on, the game fills the TV and the phone
  shows "Playing on your display" with your controls, whether you start mirroring
  before or during a game. Share log notes when the app asks for the TV and when it
  connects.

## 0.6.12

- **Stays signed in.** The Xbox sign-in lasts a few hours, and after the app sat in
  the background for a while everything failed until you closed and reopened it.
  NexusOS now renews the sign-in when you come back to it and before a game starts,
  and if Xbox still turns a request down it renews once and tries again. You only
  have to sign in again if Microsoft ends the sign-in itself. Share log shows each
  renewal.
- **Games open from Search.** Opening a game from a genre in Search (like Racing)
  could land on the Social tab instead of the game.
- **TV mode with AirPlay.** With Screen Mirroring to a TV, the game now gets the TV
  to itself, full screen, and the phone shows "Playing on your display" with your
  controls. Before, iOS just mirrored the phone's screen. Share log notes when a
  display connects.
- **Layout versions in the log.** Official touch layout versions show in Share log
  instead of being hidden as addresses.

## 0.6.11

- **Play with a keyboard and mouse on iPad.** WASD moves, the mouse looks, left click
  is RT and right click is LT, Space is A, and the rest of the controller is on keys
  nearby. Cloud games made for a mouse and keyboard get them as they are instead.
  The pointer hides and stays in the game while you play full screen. F1 or the `
  key opens the quick menu.
- **Change the keys.** Settings > Mouse & keyboard has the key map (tap an action,
  press a key or mouse button), mouse look speed, invert, and a choice of Auto,
  Always as a controller, or Off. Your keys match the Linux app's defaults.
- **Use the menus with a keyboard.** Arrow keys move, Return selects, Esc goes back,
  [ and ] switch tabs and F1 or ` goes home.
- Touch controls step aside for the rest of a game once you use the keyboard or mouse.

## 0.6.9

- **Xbox's own touch layouts.** When a game that has an official touch layout starts,
  on cloud or Remote Play, NexusOS now downloads it, keeps a copy on your device and
  shows it, with the game's own button pictures. The game can switch between its
  layouts as you play (for example on foot and in a vehicle), and buttons it hides
  or shows follow along. Your own layouts and the GTA VI layout still come first when
  you pick them, and every layout is still in the touch menu.
- **The log says whether it worked.** Share log notes each game's layout download,
  its version and which layouts it holds, or why it couldn't load.

## 0.6.8

- **Remote Play touch layouts in the log too.** When you stream a game from your Xbox,
  the log now notes the touch layouts Microsoft lists for that game and where its
  layout bundle would download from. The log also notes where one cloud game's
  layout bundle downloads from. Like 0.6.7, this only helps find out whether
  NexusOS can use Microsoft's layouts.
- **Share log keeps version numbers.** Layout versions like 1.0.2.3 were hidden as if
  they were network addresses. Share log still removes sign-in tokens, real network
  addresses and other private details. Nothing else changes.

## 0.6.7

- **Notes on official touch layouts in the log.** When NexusOS opens, the log now says
  how many cloud games have their own touch layouts from Microsoft, with the details
  for the first three. This is to find out whether NexusOS can use those layouts.
  Share log still removes sign-in tokens and other private details. Nothing else
  changes.

## 0.6.6

- **An animated NexusOS logo when the app opens.** The launch screen now shows the
  NexusOS logo instead of the controller, and it comes alive: a light runs round the
  ring, the glow swells, a shine crosses the N and the name appears. It stays up while
  your saved sign-in is restored, then opens into Home. With Reduce Motion it simply
  fades.
- **A console-style look.** Flatter buttons with tight corners and a solid green for
  the main action, square-cornered tiles, cards and chips, and filter chips that turn
  white when selected.
- **Console-style controller focus.** The focused item gets a white outline with a
  green glow and grows a little, as on a console dashboard. Rows in lists and switches
  stay put.
- **Button hints.** While you use a controller, the corner shows what A, B and Y do
  (and LB RB on iPad).

## 0.6.5

- **Touch controls made for GTA VI.** A layout built from the game's own control list:
  a move stick that runs when pushed to the edge, a pad to look, and fire, aim, jump,
  cover and weapon wheel where your thumbs rest. It loads by itself when you start
  GTA VI from its game page; from the Xbox's Home screen, pick it once in the quick menu.
- **Driving mode.** Tap Y to get in a car and the layout switches to pedals, a
  handbrake and a horn on the stick. Tap Y again to get out and it switches back. If it
  guesses wrong, tap the walk or wheel badge at the top to switch it yourself.
- **Cloud games can switch your touch layout.** Games made for Xbox touch now tell
  NexusOS which of their layouts to show as you play. The log notes each switch as
  `Touch layout hint from the game`.
- The driving controls can't be moved in the layout editor yet. B and X show plain
  letters, because GTA VI's published controls don't say which one reloads.

## 0.6.4

- **Game Mode.** NexusOS now tells iPadOS and iOS that it's a game, so Game Mode can
  turn on while you play full screen. It cuts background work and lowers Bluetooth
  controller latency.
- **Video traffic marked as interactive video.** The stream's network sockets now ask
  iOS for the interactive-video class (as Moonlight does), and the threads that handle
  packets run at the highest priority. The aim is to stop the iPad's Wi-Fi from taking
  the regular ~100 ms naps seen in 0.6.2 and 0.6.3 logs. The log says
  `video sockets marked as interactive video` when it took effect.
- **Frame rate note.** An Xbox at home can ignore the 30 fps request and keep sending
  60; the setting now says so.

## 0.6.3

- **Home comes alive.** The background takes its colours from the game you played
  last and drifts slowly behind everything. It pauses in Low Power Mode, during a game
  and with Reduce Motion on.
- **Jump back in.** The first card on Home is what you played last, where you played it
  and how long ago. Resume starts it again in one press (it's where the controller
  starts), on the same Xbox or in the cloud, with your Smoothness setting.
- **Sounds and feel.** Soft clicks as focus moves, a fuller one on select, a lower one
  on back, a light controller rumble when you press A and a short chime when NexusOS
  opens. The focus ring now glides between items. Turn the sounds or the chime off in
  Settings, App; they follow the silent switch and never play during a game.
- **Friends on Home.** Who's online and what they're playing, with their game's art.
  When you have their game, A (or a tap) starts it on your Xbox or in the cloud, and
  you join them from the Xbox guide. X opens their profile. Friend pages get the same
  Play together button.
- **Connection check before you play.** A green, amber or red dot on each Xbox, on the
  Jump back in card and on game pages, from your network now and how your last session
  on this network went.
- **Smoothest now hides short Wi-Fi pauses.** Some Wi-Fi networks stop delivering for
  about a tenth of a second at a time, often once a second, which shows as a regular
  hitch that a frame of cushion can't cover. *Smoothest* now holds back enough
  (up to about 120 ms) to play straight through those pauses, at the cost of slower
  response. *Balanced* is unchanged.
- **30 fps option.** Settings, Picture & connection, Motion has a **Frame rate** choice.
  For a game that runs at 30 fps, asking the Xbox for 30 looks the same and halves what
  the Wi-Fi has to carry. Applies from the next game.
- **Clearer logs for jitter.** The log now notes how often video stopped arriving and
  for how long, how many frames were repeats (a 30 fps game in a 60 fps stream), and
  whether NexusOS itself held anything up, so the cause of a hitch is easier to tell.

## 0.6.2

- **Smoother picture on Wi-Fi.** Frames used to go on screen the moment they arrived,
  so Wi-Fi's uneven delivery (two frames together, then a gap) showed as jitter. A new
  **Smoothness** setting (Settings, Picture & connection, Motion) evens them out:
  *Balanced*, the default, adds at most one frame of delay and only as much as the
  network needs; *Smoothest* allows up to three; *Lowest latency* is the old behaviour.
- **Calmer recovery from Wi-Fi loss.** When packets go missing, NexusOS asks your Xbox
  to resend them. It used to ask again every 40 ms, so during a burst of loss the Xbox
  sent the same packets several times over a link that was already struggling. With
  Balanced or Smoothest it now waits longer between each repeat, and the stream's
  bitrate backs off and recovers more gradually instead of jumping straight back to
  the maximum.
- **Less input lag.** Controller input used to wait for the next 8 ms send slot; it now
  goes out as soon as it changes.
- **Use the app with a controller.** With an Xbox, DualSense or other controller
  connected, the D-pad or left stick moves a green focus ring around the menus, A
  selects and B goes back. LB and RB switch tabs, the Xbox button goes to Home, Menu
  opens Settings, X adds the focused game to your favourites and Y opens Search.
  Pickers and sliders change with left and right. Touching the screen hides the ring.
- **Quick menu from the controller while playing.** Press View and Menu together to
  open the quick menu and again to close it. The game gets no input while the menu
  (or the mini player) has the controller.

## 0.6.1

- **Fixes Remote Play on mobile data failing after a first attempt that went wrong.**
  When the first attempt failed for a reason unrelated to the network (your Xbox sent
  back a reply that couldn't be used), NexusOS still switched to its other way of
  connecting for the second attempt. On mobile data that meant IPv4 only, which can't
  reach home, so the second attempt timed out too. Now only a real network failure
  switches the way of connecting.
- **High-quality profile turns itself off if your Xbox can't use it.** In your log the
  Xbox's reply to the High-quality video profile was unusable every time, costing the
  first attempt (about 15 seconds). NexusOS now notices, tells you, switches the
  setting off and starts with the standard profile next time.
- Remembering the way of connecting that worked on each network now records the one
  actually used, even when the second attempt didn't switch.

## 0.6.0

- **Connects faster.** The phone now finds its network addresses while Microsoft and
  your Xbox set up the session, instead of afterwards, and stops looking half a second
  after it finds its public address instead of three seconds. The sign-in pass for the
  connection is fetched alongside the start too. Expect a few seconds less every time.
- **Gives up on a dead end sooner.** If the first way of connecting hasn't found a path
  to your Xbox after 8 seconds, NexusOS moves straight on to the other way (IPv4 or
  IPv6) instead of waiting 30 seconds. A working path connects in under a second.
- **Back to 1080p.** Tapping *lower quality* when the connection struggled used to
  switch you to 720p for good. It now lasts for that game only, and the next one starts
  at your usual quality. If you were stuck on 720p, you're moved back to 1080p once.
- **Wake my Xbox when NexusOS opens** (Settings → Picture & connection, off by default).
  A sleeping console is already on by the time you've picked a game.
- **Gets ready on the game page.** Opening a game that's installed on your Xbox now does
  the early connection check that *My Xbox* already did.
- **Step-by-step timing in the connection log.** Each attempt now logs how long every
  step took, so a shared log shows exactly where a slow start spent its time.

## 0.5.0

- **Starting a game on your Xbox works.** *Play on* now sends the start command once
  Remote Play is up (sent earlier, the console could drop it and stay on its home
  screen), and if the Xbox refuses it you're told why.
- **Fast connections everywhere.** NexusOS remembers which way of connecting worked on
  each network and uses it first next time. Wi-Fi away from home (a friend's, a hotel)
  now tries IPv6 straight away instead of after a 30-second IPv4 attempt.
- **Keep playing when you leave the house.** When the phone moves from Wi-Fi to mobile
  data (or between networks) mid-game, the stream reconnects straight away on the new
  network instead of freezing.
- **Picture in Picture over other apps.** Leave the app mid-game and the stream keeps
  playing in a floating window (sound and controller included), or tap *Float* in the
  stream menu. Tap the window's button to come back. Sharpening pauses while it floats.

## 0.4.3

- **Says when your Xbox doesn't wake up.** If the console still isn't on a minute after
  NexusOS wakes it, you now get that straight away, with what to check on the console,
  instead of several minutes on *Connecting* followed by *Server never registered*.
  *Connect anyway* tries Remote Play without waiting; *Reconnect* wakes it again.
- **Faster Remote Play on mobile data.** On mobile data the first attempt now offers
  IPv6 as well as IPv4, which is what reached the console in testing, instead of
  spending about 45 seconds on IPv4 alone first. On Wi-Fi nothing changes.
- **About 7 seconds quicker to connect everywhere.** NexusOS no longer waits for a
  public address server that doesn't answer once it already knows its public address.

## 0.4.2

- **Share connection log.** When a stream fails, *Share log* sends a record of what
  happened (also in Settings → About). Sign-in tokens, account and console ids,
  e-mail and IP addresses are removed first.
- The connecting screen shows how long it has been waiting.
- **Remote Play away from home: IPv6 on the retry.** If the first attempt can't find a
  route to your Xbox, the automatic second attempt also tries IPv6, which many mobile
  networks use. Connecting at home works as before.

## 0.4.1

- **Remote Play away from home.** On mobile data or someone else's Wi-Fi, a
  sleeping Xbox could miss the request and the stream sat on *Server never
  registered*. NexusOS now wakes the console first, waits for it to come on, then
  connects. If it still doesn't answer, it wakes it and tries once more.
- A clearer message when the Xbox can't be reached, with what to check on the console.

## 0.4.0

- **Play your console's games.** A game's page offers *Play on* each of your Xboxes
  it's installed on: NexusOS starts the game on the console and opens Remote Play.
  Games the cloud also streams offer *Play from the cloud* too. Console-only games
  (including ones not on Game Pass) appear in *On your Xbox* on Home, under each
  console in My Xbox, and in Search.
- **Sharper picture.** Optional GPU sharpening makes streams look crisper (Settings →
  Picture & connection, or the in-game menu). Off by default while it's new.
- **Fill the screen.** Pinch the game to fill a tall phone's screen; pinch back for
  the whole picture.
- **Controllers.** Stick and trigger dead zones for drifting controllers, and button
  presses are sent the moment they happen.
- **Connection warnings.** If the connection struggles mid-game, a banner offers a
  one-tap switch to a lighter picture.
- **New Settings.** A short main page with separate pages for picture, controllers,
  touch, motion, account, updates and about.
- **Polish.** One button style throughout, larger touch targets (44 pt minimum) and a
  clearer in-game menu button.

## 0.3.1

- **In-app updates.** NexusOS checks GitHub for new iPhone and iPad builds and
  installs them through SideStore or AltStore (or downloads the .ipa).
- **Gyro steering fixed.** Steering no longer pulls to one side: wherever you hold
  the phone when steering starts is straight ahead, and it works in either landscape
  direction. Recenter it from the stream menu.
- **Better gyro aiming.** Turning is measured around the real vertical, so it works
  however far back you tilt the phone; slow turns are no longer swallowed by the
  game's dead zone. Horizontal and vertical can each be inverted.

## 0.3.0

- Per-game touch layouts (presets, community layouts made for the game, your own),
  with an in-stream editor.
- Gyro aiming and tilt steering, game rumble, button remapping, controller battery.
- Stream menu: picture presets, volume, screenshots, friends playing, achievements.
- Queue position, mini player, reconnect, achievement toasts, connection check,
  external displays.
