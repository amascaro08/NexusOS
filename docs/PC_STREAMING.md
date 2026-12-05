# Native PC streaming (experimental)

The v0.5 implementation runs inside NexusOS using the existing native decoder,
frame mailbox/pacer, GPU renderer, controller filtering and stereo audio output.
Install Sunshine on the host PC; a separate Moonlight frontend or browser on the
Ally is not required. Microsoft sign-in is required only for Xbox services.
Real Sunshine-PC/original-Ally acceptance remains pending; this feature is off by
default. Software fixtures do not establish hardware playback or battery gains.

## Connect

1. Open Library → PC streaming (experimental) → Enable native PC streaming.
   From sign-in, Browse offline provides access to Library and system settings.
2. Enter the PC's numeric IP address with the controller keypad or physical keyboard.
   An address without a port uses GameStream HTTP port 47989. A custom HTTP port
   can be entered as `IP:port` (IPv6 socket notation uses brackets).
3. Select Pair with PC. Enter the displayed one-time PIN in Sunshine's interface
   on the PC. B/Cancel cancels the attempt; leaving this panel or starting gaming
   also requests cancellation. A host-side prompt may need dismissing on the PC.
4. Select Load apps from the saved PC, then Play for the desired app. Use
   Stream settings for that PC to request 720p/1080p, 30/60 FPS and 5–50 Mbps presets.
   These are requests; the host and available resources determine actual output.
5. Open the usual NexusOS guide to return Home, show diagnostics or disconnect.
   Guide/menu input is filtered before PC forwarding. Disconnect detaches the
   client controller and leaves the PC app running. Selecting the same active app
   resumes it; NexusOS refuses a different active app instead of quitting it.

Start testing on the same LAN at 720p60 / 10 Mbps, then try 1080p60 / 20 Mbps.
Internet traversal, router forwarding and host accessibility are not configured
by this initial implementation. A reachable host is required; no relay service
or remote wake is promised.

## Supported boundaries

- Generation-7 Sunshine-compatible control, H.264 SDR / BT.709 limited-range request,
  stereo Opus, one virtual Xbox-style controller. Existing hardware-decoder fallback
  and optional zero-copy settings still apply.
- Explicit numeric host address, private saved pairing, current app listing,
  launch/resume, user disconnect and fresh connection after restart/wake.
- No idle PC scans, discovery polling, artwork downloads or new background timers.
  Host requests happen only on explicit load/pair/app actions and connection setup.
- Bounded recovery after an established PC connection is available in v0.6 (see below).
  Setup failures require explicit retry/repair. DNS/mDNS discovery, Wake-on-LAN,
  HEVC/AV1/HDR, microphone/clipboard forwarding and multiple gamepads are not implemented. Rumble currently uses bounded short pulses; sustained effects
  need host/Ally validation. PC apps are not merged with Xbox/Steam editions.
- Xbox RTT/loss/REMB, network adviser observations and automatic refresh matching are
  not repurposed for PC sessions. Adaptive power must hold when qualified evidence
  is unavailable; existing explicit fixed/manual power modes remain available.

## Diagnostics and private data

The PC detail panel labels accepted decoder submissions, queue overflow, recovery
gating, decoder outputs/errors, audio concealment requests and callback errors.
None is an actual displayed-frame count. PC RTT, packet loss and measured bitrate
are unavailable. Common source-RTP timing, decoder and mailbox observations retain
separate meanings; no compositor feedback is fabricated.

Identity and saved hosts live in `pc-streaming/` under NexusOS's existing per-user
data directory (normally `$XDG_DATA_HOME/nexusos/pc-streaming`, with XDG's standard
home fallback). The root is owner-private, ordinary files are mode 0600, writes are
atomic and insecure/symlink/corrupt records are refused without silent reset.
AppImage Desktop/Gaming Mode use the same user data location. Flatpak uses its
sandbox's data location and therefore has separate pairing data.

PINs, private keys, pinned certificates, host addresses, private control/RTSP URLs
and input encryption keys are excluded from PC diagnostic snapshots. Certificate
proof must complete before host trust is returned for persistence; app control is
mutual TLS with the exact saved server certificate, without HTTP fallback.
Remove saved PC is a reviewed local action; it does not revoke Sunshine's host-side
pairing or stop applications. Ordinary settings reset/release rollback preserves
these separate records. To revoke a client on the host, use Sunshine's own controls.

For developer evidence and exact vendored revisions see [PC_STREAMING_AUDIT.md](PC_STREAMING_AUDIT.md).

## Reconnection — v0.6

With Streaming → Automatic reconnection enabled, an established PC connection that
ends unexpectedly can retry after 1, 3 and 7 seconds (at most three unstable recoveries).
A fresh authenticated launch/resume is used each time; keys are not reused. The saved
same-app constraint and certificate validation remain in force. Setup/authentication
failures never start a retry loop. Thirty seconds with fresh video rearm the budget.
Disconnect cancels a pending retry; disabling automatic reconnection cancels the
scheduled attempt. Changed pairing/certificates require explicit user repair.
No host app is implicitly quit. Discovery, Wake-on-LAN and reliable remote-state
restoration remain future work. Test actual host/Ally behaviour before depending on it.
