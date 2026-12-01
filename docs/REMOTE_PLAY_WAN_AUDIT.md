# Native Remote Play outside the home

Reviewed 2026-11-30 against NexusOS `9ab3ca2` (unreleased 0.1.31).

## Product constraint and observed comparison

Remote Play stays inside NexusOS's native Rust/WebRTC/media/UI pipeline. The Xbox
website is a protocol and behavior reference, not a browser handoff or embedded web
replacement. The owner confirmed Xbox Remote Play at xbox.com/remoteplay works on
an iPhone's cellular connection. NexusOS on the Ally through the phone's Optus
hotspot never shows the Xbox picture and eventually reconnects. Xbox reports Open
NAT. These are owner observations, not an instrumented paired test.

This establishes that an internet path works for the phone/browser client. It does
not establish that a tethered client has the same address family, NAT mapping,
selected route, codec or session negotiation. Do not infer that port forwarding,
a carrier block, a relay requirement or decoder failure is the cause.

## How the connection is established

Microsoft's service authenticates the account and starts an xHome session on the
owned console. Session signaling exchanges media descriptions and candidate
endpoints. ICE checks possible network paths; STUN helps discover mapped addresses.
A TURN relay is a distinct option requiring an authorized server and credentials,
not a generic server URL to substitute. After a path and encrypted transport are
established, control/message/input channels and the video decoder must start too.
A successful session HTTP request or ICE check alone is not proof of a picture.
See [ICE, RFC 8445](https://www.rfc-editor.org/rfc/rfc8445).

Microsoft documents the browser Remote Play product in its
[April 2025 announcement](https://news.xbox.com/en-us/2025/04/16/xbox-april-update-buy-games-xbx-app-stream-your-own-game-console/).
It does not document the proprietary xHome handshake there. The public Xbox
`play/consoles` page was also inspected without signing in: 39 initial script URLs
were checked. Its [8128.1aca8038 client chunk](https://assets.play.xbox.com/playxbox/static/js/8128.1aca8038.chunk.js)
passes session `serverDetails` as connection `serverInfo` and contains IPv4/IPv6
endpoint and `stunServerAddresses` fields. Retrieved bytes had SHA-256
`b8f69c5f1c14e589eb665b84ad36dcff54f25e82cbac2640998a8766b32e50d2`.
This verifies the fields exist in a current public client bundle; it does not prove
which runtime route/relay or candidate wire representation the owner's successful
session selected. Lazy-loaded modules were not exhaustively inspected. The
comparisons below include primary open-source implementation observations. No
authenticated website capture from the owner's phone/Ally was available.

## Verified v0.1.31 baseline differences and coverage

| Area | NexusOS v0.1.31 | Evidence and implication |
| --- | --- | --- |
| Native transport | Rust WebRTC plus native H.264/Opus pipeline | Browser transport concepts can be implemented here; no browser architecture is required. |
| STUN configuration | `WebRtcTransport::try_new` fixes Google STUN; no session override | iGreenLight reads `serverDetails.stunServerAddresses` before peer creation. Session-provided traversal configuration is a concrete missing capability, not yet a diagnosed cause. |
| Console address candidates | Uses `/ice` candidates and Teredo-derived IPv4 endpoints | Better xCloud observes `/configuration` and adds the returned console IPv4/IPv6 endpoints. NexusOS has no `/configuration` request/parsing path. |
| Candidate wire format | Removes `a=`, includes username fragment, normalizes/deduplicates, sends serialized candidate entries and an end marker | Already covered in `nexus-proto/models.rs` and `nexus-xbox/client.rs`; do not blindly replace the working wire shape with a different client's representation. |
| Address family | Prefers one outbound family (IPv4 default), preserving an earlier working-console workaround | Investigate IPv6-only/translated tethering with actual local/remote candidate-family and selected-pair evidence. Do not enable all families indiscriminately and regress LAN. |
| Connection status | A peer explicitly reporting Failed aborts, but a 30-second peer wait can still continue into Connected | This inherited timeout path can overstate progress. Separate actual peer establishment, control readiness, packets, decoder output and displayed first frame in the next connection-state increment. |
| First-picture recovery (0.1.31) | Shows waiting/counter-based state; Remote Play can request a keyframe at 3/10/17 seconds through the control-ready gate | Helps recover or identify startup stage, but cannot repair a missing network path. Existing 20-second no-picture deadline and reconnect limits remain. |

Primary source comparisons, pinned for reproducibility:

- [Better xCloud f883d59](https://github.com/redphx/better-xcloud/blob/f883d590f15e17cf26d5612128e84d5e1cd8f04b/better-xcloud.user.js): configuration interception and console-address candidates.
- [iGreenLight ICE helpers 83365f2](https://github.com/andreencar/iGreenLight/blob/83365f249ea59c6bff2b84691e2b31e64b44f9f1/Sources/Streaming/ICE.swift): session STUN parsing and outbound candidate normalization.
- [iGreenLight stream setup 83365f2](https://github.com/andreencar/iGreenLight/blob/83365f249ea59c6bff2b84691e2b31e64b44f9f1/Sources/Streaming/StreamSession.swift): configuration before peer creation and supplemental console endpoints.

These projects were studied for behavior only; no implementation was copied.

## Implemented in v0.1.32

NexusOS now requests optional xHome configuration after provisioning with a two-second
total deadline and a 64 KB response cap. A typed allowlist retains up to four valid
unauthenticated UDP STUN URLs and at most three explicit console endpoints; raw
configuration, SRTP keys and service errors never enter logs or reports. Unsupported
or unavailable hints use the known baseline. Cloud sessions skip the request and
reset native STUN to baseline, preventing a home session's settings from leaking
into the next cloud connection. Advertised console endpoints supplement existing
remote ICE/Teredo entries, preserve their media sections, and are deduplicated.
The native transport keeps its existing STUN server as an additional fallback.

The peer wait now fails honestly on timeout instead of emitting Connected or
VideoTrackAvailable without a confirmed peer. It retains its 30-second bound. No
codec, bitrate, pacing, browser architecture, TURN credentials, recurring polls or
idle workers are added. No claim of a successful Optus/Ally connection is made yet.

Tests exercise hint validation/deduplication and bounds; optional/malformed/slow
HTTP configuration, privacy-safe errors, real streamed-response size limits,
configuration before offer creation, preserved original remote candidates, cloud
isolation/reset, cancellation during configuration, and peer timeout state.

## Owner retest after v0.1.32

The owner retried the Ally through the phone hotspot and received the peer-timeout
message: the console session started but no network path was confirmed. The issue
therefore remains unresolved after the first traversal increment; this is a
peer-establishment failure, not evidence of a decoder or frame-pacing problem.
A local log export is requested to inspect actual hint counts and candidate types/
families. The owner has not tested the website on the Ally; the same-Ally comparison is
still unavailable, so client behavior versus tethering differences is not isolated. No router/carrier cause or relay requirement
is inferred from the phone's direct-cellular success.

## Current web-client ICE comparison and native retry in v0.1.33

The public [WebRTC stream module](https://assets.play.xbox.com/playxbox/static/js/web-rtc-stream.d6f6b903.chunk.js)
(SHA-256 `0e1d97750113681c7c2d1edfc7910c1b2915055450a7cfde8fc7a0a54fef73d2`)
collects every local ICE candidate as a serialized RTC candidate object and sends
those strings under a plural `candidates` key, with a bare `a=end-of-candidates`
marker. The [session SDK module](https://assets.play.xbox.com/playxbox/static/js/8128.1aca8038.chunk.js)
passes the resulting string to the session `/ice` POST. Its serialization helper
preserves string inputs rather than JSON-encoding them again. This is observed
public source behavior; no authenticated phone/Ally session capture was available.

NexusOS's legacy envelope instead uses `messageType` and a singular `candidate`
array, with a serialized-object end marker, and prefers one address family.
Existing comments calling that the current official format were outdated. The
working legacy path is retained for the first attempt and for cloud. After an
unconfirmed xHome startup peer fails negotiation, an already-allowed retry can use
the observed browser envelope and all gathered families, within the same two-attempt
budget. Each explicit new launch starts with the baseline again. No browser process
or embedded web player is added, and no TURN credentials are invented.

This is a concrete compatibility improvement, not proof of the Optus failure's
cause or a claim that an ICE-format difference alone explains it. New local logs
include exchange mode and ICE gathering/connectivity state transitions (no addresses
or credentials), since an overall peer timeout can include either unresolved ICE
or a later encrypted-transport handshake stall. The new native fallback needs
physical testing. B/Back now cancels connecting and failed views; connected game
input remains owned by the stream.

## Failure resource cleanup in v0.1.33

After terminal failure, the existing error view remains available while the peer,
session keepalive, statistics polling and input/control timers are released. The
server receives one best-effort DELETE with a five-second deadline. Host audio and
video are cleared on failure and after peer closure, covering a final callback
that races with shutdown. Late progress cannot revive a failed session, and a
completion from an old failure does not clear a newly starting stream. Peer closure
and creation share a lifecycle guard. Existing startup/reconnect budgets are retained;
no new idle polling is introduced. Tests observe no
new keepalive/input traffic over three simulated keepalive intervals after failure
and confirm that a fresh session starts successfully. Hardware power and Optus
connection acceptance remain unmeasured.

## Acceptance and remaining evidence

1. Retest working downstairs/upstairs mesh Remote Play, cloud streaming, cancelled
   attempts, credential expiry, ICE timeout, first video and repeated reconnect caps.
   Retest on the actual Ally/Optus hotspot before claiming the owner's issue fixed.
2. Compare the Xbox website and NexusOS on the **same Ally hotspot connection**,
   sequentially with the previous session closed. This is a diagnostic comparison
   only; shipped play remains native. If the website also fails on the Ally, the
   phone's direct-cellular success does not isolate a NexusOS-specific failure.
3. Candidate type/family summaries and numeric hint counts are logged without
   addresses. Selected-pair characteristics still need a native stats increment;
   do not infer relay use, symmetric NAT or a codec cause from Open NAT or a
   successful signaling request alone. Initial connection failure remains distinct
   from playback stutter capture.

## December 1 owner retest and v0.1.34

The owner observed signalling HTTP 401 on multiple Wi-Fi networks. A subsequent
Desktop Mode reconnect worked normally, but the Optus hotspot still reported
“console session started, but no network path was confirmed”. Waking the console
succeeds; neither that nor signalling success establishes a native media path.
The same-Ally Xbox website comparison remains untested; no new log export was
received at this point. The root cause of the hotspot failure remains unconfirmed.

v0.1.34 adds bounded xHome token recovery on HTTP 401, serializes refresh-token
rotation (including Passport transfer-token acquisition), preserves existing session
hosts and the /connect transfer token, and classifies persistent rejection as
authentication failure rather than retryable signalling. This is not evidence of
a hotspot traversal fix. Its separate Wi-Fi change tracks the requested activation
as documented by [NetworkManager](https://networkmanager.dev/docs/api/latest/gdbus-org.freedesktop.NetworkManager.Connection.Active.html), confirms adapter ownership and SSID, and preserves profiles after unsuccessful
handover. The owner switches networks using the NexusOS panel. Device acceptance
for both changes still requires an updated-build retest.

### Supplied v0.1.32 diagnostic evidence

The subsequently supplied `nexusos-diagnostics-20261130-181039.txt` identifies
v0.1.32, AppImage, Bazzite 45, original ROG Ally, and Gamescope. It is an older
export, not evidence that the latest build is installed or that v0.1.33 failed.
No raw owner logs, addresses, or credentials are copied into the repository.

- A successful attempt reaches ICE Connected and peer Connected about 9.8 seconds
  after startup. The transient “no candidate pairs” warning also appears on this
  successful attempt; it alone does not establish a failure cause.
- Both later failed attempts provision successfully, receive an SDP answer and
  HTTP 200 ICE responses, and gather two local UDP IPv4 candidates (host and srflx).
  Seven remote candidates expand to eleven. ICE enters Checking, never records
  Connected, then enters Failed around the peer deadline on each attempt. No
  media reaches the decoder. This points to candidate connectivity establishment,
  rather than a decoder or post-ICE DTLS failure for these captured attempts.
- This export does not contain the subsequently reported signalling HTTP 401.
  It predates the browser-compatible candidate-envelope retry and terminal cleanup
  in v0.1.33. A v0.1.33+ retest/export is still needed to assess those changes.
- Wi-Fi association observations include two brief link interruptions. They do not
  establish why a later manual switch fails. The Wi-Fi power-saving helper reports
  exit 127 on both successful and failed streaming attempts, so that warning does
  not isolate the hotspot cause either.

Do not infer a carrier/NAT, ASUS binding, or firewall root cause from this export.
The same-Ally website comparison and a current-build diagnostic remain useful
follow-up evidence; playback in NexusOS remains native.

### Supplied current v0.1.33 diagnostic evidence

The later `nexusos-diagnostics-20261201-074622.txt` identifies v0.1.33 in Desktop
Mode on the AppImage install. Unlike the earlier export, it captures the reported
HTTP 401 errors and the compatibility retry:

- Multiple /play attempts fail with HTTP 401 before provisioning. A later startup
  renews stream tokens, after which /play, SDP and ICE exchange succeed. That supports
  keeping authentication recovery separate from the unresolved traversal failure.
- The later streaming attempt tries LegacyPreferredFamily, then BrowserCompatible.
  Both gather two local IPv4 candidates and receive seven remote candidates, expand
  them to eleven, and remain in ICE Checking until the peer deadline. The compatibility
  retry ran and did not establish a path in this captured hotspot test. No successful
  native hotspot playback is claimed. Failure remains before ICE Connected/video.
- NetworkManager explicitly rejects the selected saved Wi-Fi profile because its
  interface name does not match the current adapter. The old selector chose the first
  same-SSID profile regardless of compatibility. v0.1.34 instead intersects same-SSID
  profiles with Device.AvailableConnections, retains profiles belonging to other
  adapters, and provides repair guidance if none is compatible.
- Console discovery repeats HTTP 401 requests at sub-second intervals while launch
  authentication is still renewing. The shell discarded its retry deadline whenever
  a controller temporarily cleared its error during an in-flight request. v0.1.34
  retains that deadline until loading finishes, restoring the existing 5–60 second
  backoff and avoiding unnecessary requests/UI wakeups. No measured battery gain is
  claimed. xHome requests also use the one-shot credential recovery path.

This evidence supersedes the earlier “current-build export pending” status. There
is no need to ask for another identical hotspot retry to establish that v0.1.33's
compatibility fallback failed. A same-Ally Xbox website test on the same hotspot
would distinguish native-client differences from the additional hotspot path;
that comparison is still untested. It is diagnostic only, not a browser handoff.

## v0.1.34 hotspot success, video stall, and v0.1.35 follow-up

The owner first clarified that Edge's initial successful test was on normal Wi-Fi,
then explicitly confirmed Edge connecting through the Ally's phone hotspot. Native
v0.1.34 subsequently connected through the hotspot too, but slowly. While loading
a game, video stopped; automatic reconnect stayed at connection establishment.
This establishes working paths in both clients, not stable native hotspot playback.

The supplied `nexusos-diagnostics-20261201-082658.txt` identifies v0.1.34. During the
stall it records ongoing video bitrate around 2 Mbps and increasing NACK counters,
while assembly, decoder input and decoded output progress stop with zero decoder
errors. After a keyframe request, the supervisor logs “video stopped” and closes the
peer at its existing ten-second deadline. Reconnect provisions and exchanges SDP/ICE,
but its first attempt remains in ICE Checking until Failed; the compatibility retry
is cancelled before its deadline. The bounded export does not retain the original
successful startup, so its delay cannot be measured from this file. No raw logs are
committed.

A local RTP reproduction found a real matching-stage bug: a full 32-frame jitter
queue rejects new timestamps before running its drain, so expired partial frames
can permanently occupy every slot. v0.1.35 drains the expired/ready queue on this
path, without expanding its bounds or discarding a late completion of an existing
frame. It can recover a fresh keyframe on the existing peer. The old log lacks queue
occupancy, so this reproduction is not proof of that individual incident's cause.

The published native dependency patch [webrtc 0.21.2](https://github.com/webrtc-rs/webrtc/releases/tag/v0.21.2)
includes [late NAT triggered checks](https://github.com/webrtc-rs/rtc/issues/282) and
[older-peer nomination handling](https://github.com/webrtc-rs/rtc/issues/299). Our
public-agent tests fail on 0.21.1 for both cases and pass on 0.21.2, while an
unauthenticated request is still rejected. This is concrete interoperability
coverage, not proof of the Xbox's actual STUN packet shape in the captured failure.
The patch also includes the upstream DTLS/SCTP/packet-handling corrections. IPv4
binding, retry budgets, codec selection, bitrate policy and browser handoff behavior
are not changed by this dependency update.

The owner also reports repeated desktop Wi-Fi power-save password prompts. v0.1.35
uses a noninteractive polkit precheck and bounded helper execution, checking the
same canonical program path that [pkexec resolves](https://github.com/polkit-org/polkit/blob/main/src/programs/pkexec.c).
The optional installer rule covers the fixed /usr/local and Bazzite /var/usrlocal
helper paths for local active wheel users only. Runtime tuning skips if not already
authorized; only explicitly running one-time setup asks for administrator approval.

## Latest owner comparison — December 1, v0.1.39 preparation

The owner reports the latest installed build connected through the Optus phone hotspot
and sustained playback, with slower startup than the website and a 720p → 1440p FSR HUD.
The selected profile was custom or uncertain; no new export or timed paired test establishes
startup stages, requested quality or the cause of the difference. The label means local
upscaling of decoded video, not additional source detail. The native path remains in NexusOS.

A separate home-network test had a visible pause and retained 415 ms decoder-input maximum.
Preview opened a report after disconnect, but Submit had no visible result and repository
issues contained no report when checked. Stutter and upload causes remain unconfirmed.
The next release adds explicit request/decoded/output fields, retained-window labels and
submission/local-export feedback; it does not claim to fix startup latency or this pause.

## Retained setup observations — v0.1.40

Setup history now survives the rolling log tail and disconnect, retaining the latest four
attempts with numeric milestones and outcomes. This enables the owner's slow successful
hotspot startup to be compared with failed/retried attempts without changing traversal.
No new paired device measurement has been received. Earlier authentication, retry delay and
first video/display timing are not included; obtain wall-clock first-picture timing and a
Save logs export for comparison. The v0.1.39 reporting feedback also needs owner validation.
