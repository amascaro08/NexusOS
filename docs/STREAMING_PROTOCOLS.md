# Xbox service protocols used by NexusOS

## v0.2.0 measured network inputs

The existing native transport samples selected/nominated/successful ICE-pair STUN
RTT asynchronously, with a single outstanding query, timeout, one-second collection
limit and 30-second response freshness. Arbitrary candidate pairs and stale counters
are not treated as fresh latency. RFC 3550 RTP interarrival jitter is separate from
ordered assembly wait. Packets arriving after NACK can be reordered originals;
these observations do not prove retransmission success. Optional recovery/bitrate
policies consume only available evidence and preserve profile/server ceilings.

Native service-provided ICE traversal remains the working path. No unsupported
TURN endpoint, credential, entitlement override or proprietary relay is added.
Network-specific learning/profile persistence belongs to Phase Two.

Microsoft does not publish an API for third-party Xbox Cloud Gaming or Remote Play
clients. NexusOS uses the same **unofficial** endpoints as the Xbox web client, Greenlight,
XStreaming and OpenXCloud. They can change without notice; when they do, NexusOS shows an
error instead of guessing. NexusOS never bypasses authentication, subscription, ownership,
region or DRM checks: every request is made as the signed-in user with that user's tokens,
and the service decides what the account may stream.

Implementation: `crates/nexus-xbox` (HTTP), `crates/nexus-stream` (orchestration),
`crates/nexus-proto` (SDP/channels/input). Verified against the reference commits listed in
[THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).

## 1. Authentication

| Step | Request | Notes |
| --- | --- | --- |
| Device code | `POST login.microsoftonline.com/consumers/oauth2/v2.0/devicecode` | Microsoft identity platform (official OAuth 2.0 device authorization grant). Public client id of Microsoft's Xbox client (`1f907974-…`), scope `xboxlive.signin openid profile offline_access`. The user signs in on microsoft.com/link (phone or browser); **NexusOS never sees the password**. |
| Token | `POST …/oauth2/v2.0/token` (device code → access + refresh token) | Refresh token stored in the keyring |
| Xbox user token | `POST user.auth.xboxlive.com/user/authenticate` (`RpsTicket d=<msa>`) | |
| XSTS | `POST xsts.auth.xboxlive.com/xsts/authorize` for `http://gssv.xboxlive.com/` and `http://xboxlive.com` | the second is the "web token" (`XBL3.0 x=<uhs>;<token>`) |
| GSSV offerings | `POST {xhome,xgpuweb,xgpuwebf2p}.gssv-play-prod.xboxlive.com/v2/login/user` | returns `gsToken` and regional hosts; `xhome` = Remote Play, `xgpuweb` = Cloud Gaming |
| Cloud connect (LPT) | `POST login.live.com/oauth20_token.srf` (refresh → service::http://Passport.NET/purpose::PURPOSE_XBOX_CLOUD_CONSOLE_TRANSFER_TOKEN) | sent to `/connect` for cloud sessions only |

Tokens are refreshed before expiry and on 401/403. Logs and reports never contain tokens
(`nexus-diagnostics::sanitize`).

## 2. Catalogue (Cloud Gaming)

* `GET {xgpuweb}/v2/titles` — titles streamable for this account/region (entitlement
  decided by the service; *Licensed only* filter available).
* `GET {xgpuweb}/v2/titles/mru?mr=25` — the service's recently played.
* `POST catalog.gamepass.com/v3/products?market=…&language=…&hydration=RemoteHighSapphire0`
  — names, descriptions, artwork, categories (hydration of the product ids above).

## 3. Consoles (Remote Play)

* `GET {xhome}/v6/servers/home` — consoles that accept Remote Play for this account
  (`serverId`, `deviceName`, `consoleType`, `powerState`, warnings).
* `GET xccs.xboxlive.com/lists/devices?queryCurrentDevice=false&includeStorageDevices=true`
  (`x-xbl-contract-version: 4`, `skillplatform: RemoteManagement`) — SmartGlass list with
  power state and whether remote management is enabled.
* `POST xccs.xboxlive.com/commands` `{type: "Power", command: "WakeUp" | "TurnOff",
  linkedXboxId}` — wake a console in *Sleep* power mode with *Remote features* enabled.
* `GET profile.xboxlive.com/users/me/profile/settings?settings=Gamertag,GameDisplayPicRaw,…`
  (contract 3) — gamertag and gamerpic.

Launching a specific game on a physical console is **not** done: the Xbox app's "play on
console" uses a different, account-device-pairing flow that is not part of Remote Play.
After connecting, games are launched from the console's own dashboard.

## 4. Session signalling (shared by Cloud and Remote Play)

```text
POST /v5/sessions/{cloud|home}/play        {titleId | serverId, settings{osName, locale, …}}
     X-MS-Device-Info: {… displayInfo 1920×1080 …, os.name: android|windows|tizen}
GET  /v5/sessions/{kind}/{id}/state        poll: Provisioning → [WaitingForResources(queue)] →
                                           ReadyToConnect → (cloud: POST …/connect {userToken}) → Provisioned
GET  /v5/sessions/home/{id}/configuration optional traversal allowlist (2 s / 64 KB)
POST /v5/sessions/{kind}/{id}/sdp          {messageType: offer, sdp, configuration{channels…}}
GET  /v5/sessions/{kind}/{id}/sdp          → answer
POST /v5/sessions/{kind}/{id}/ice          local candidates
GET  /v5/sessions/{kind}/{id}/ice          remote candidates (Teredo `2001:` addresses expanded
                                           to their IPv4 endpoint for home consoles)
POST /v5/sessions/{kind}/{id}/keepalive    while streaming
DELETE /v5/sessions/{kind}/{id}            on disconnect; stale sessions are cleaned up first
```

`osName` selects the stream tier the service offers (`android` ≈ 720p, `windows` 1080p,
`tizen` "1080p HQ"); higher tiers are requests the service may decline. Server-side queues
(`WaitingForResources` with estimated wait) are shown in the connection screen.

## 5. WebRTC session

* One peer connection: H.264 video (profile negotiation in `nexus-proto/src/sdp`), Opus
  audio (48 kHz), optional chat audio, and SCTP data channels:
  `input` (gamepad frames, 125 Hz, vibration reports back), `control` (keyframe requests,
  resolution change), `message` (handshake, client capabilities, title events), `chat`.
* ICE: host and server-reflexive candidates (public STUN `stun.l.google.com:19302`, the
  a historical reference-client default), exchanged through the `/ice` endpoints above.
  v0.1.32 also uses valid STUN addresses and explicit console endpoints from optional
  session configuration, retaining baseline fallback and the original ICE candidates.
  v0.1.33 adds an xHome-only native retry using the current web client's plural
  `candidates` envelope and all gathered families after an unconfirmed peer; first
  attempt/cloud defaults are retained. No TURN relay is configured; neither relay
  behavior of the official client nor the cause of a specific WAN failure is inferred. See the [native WAN audit](REMOTE_PLAY_WAN_AUDIT.md).
* The server determines supported stream capabilities and actual bitrate. NexusOS
  reports RTCP feedback and has a client REMB loss-based ceiling controller
  (`nexus-stream/src/bitrate.rs`); it also requests keyframes during recovery. The diagnostics overlay shows negotiated resolution, bitrate,
  RTT, jitter, packet loss, decode/render timings and drops.

## 6. Input

Gamepad frames follow the Xbox web client's input packet format (`nexus-proto/src/input`):
buttons (A/B/X/Y, View, Menu, Nexus/guide, D-pad, bumpers, stick clicks), two sticks
(16-bit), two triggers. Rear paddles have no field in this format, so NexusOS only remaps
them locally (see [ROG_ALLY_CONTROLS.md](ROG_ALLY_CONTROLS.md)). Vibration reports from the
service drive the controller's rumble through evdev force feedback.

## v0.4 integration boundary

Power modes, local Steam support and Bluetooth do not replace the native Xbox engine
or add a browser/intermediary service. Steam IDs have a separate namespace and cannot
enter the Xbox Cloud launch handler. Offline dashboard access preserves stored
credentials but cannot launch Xbox streams without authenticated account access.
Adaptive streaming power changes supported local APU limits, not Microsoft-negotiated
quality or server capabilities. See STEAM_LIBRARY.md and POWER_MODES.md.
