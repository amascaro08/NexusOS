# Native PC streaming — v0.5 implementation audit

Status: initial experimental v0.5.0 implementation. Opt-in Library UI and shared
media/controller integration are implemented; real-PC/original-Ally validation is pending.
The existing native Xbox path remains the released baseline. No separate Moonlight
frontend, browser wrapper, cloud intermediary or new audio DSP is introduced.

## Audited components (2026-12-05)

- moonlight-common-c `f007641bd148a0d2f3b611178f4f606facb9156b`, GPL-3.0.
- Its required Moonlight ENet fork `dc2b340ad5014bdda041b331a118410569475e04`, MIT.
- nanors `5438d0e7a3740edd3986b3d844a0988113bfa228`, MIT, including its bundled OBL code.
- moonlight-qt `141ac1a289c8d42d009eac23a48ae877c3d3ed34`, GPL-3.0, used as a
  protocol/pairing reference. No Qt UI/runtime dependency is introduced.

Native transport source and notices are vendored at `vendor/moonlight-common-c`;
`NEXUSOS_VENDOR.json` records revisions and provenance. It must use its pinned ENet,
not a system libenet with incompatible ABI. Original source is unchanged; NexusOS's
narrow C integration shim lives in `crates/nexus-pcstream/native`. Native notices are staged in both packaging recipes; final package validation
is required before release. OpenSSL is a supported system/runtime
library; keep its development/link/runtime requirements explicit in packaging.

## Implementation and validation sequence

1. Native build and FFI ABI boundaries: complete the session owner, bounded access-unit
   callbacks, panic containment, input mapping and cleanup/generation guards. Local native ABI/callback, pairing, private-store, bounded XML/HTTP and loopback
   pinned-TLS tests pass. These do not establish real streaming support.
2. Typed host control, private client identity, complete five-stage generation-7 PIN
   pairing and exact server-certificate trust are implemented. A synthetic host fixture
   validates both challenge/signature proofs, rejects tampering before TLS/persistence,
   and checks launch/resume parameters. Authenticated app lists are refreshed before
   launch; another active app is refused without a remote quit. These remain control
   library tests, not a real PC playback result. Never log private keys, PINs, input encryption keys, request URLs or SDP.
3. Integrate the existing decoder, mailbox, renderer, controller shortcuts and audio
   playback. Separate PC transport stats from Xbox metrics; do not invent presented FPS.
4. Controller-friendly opt-in provider: saved hosts, pairing, app listing, launch,
   disconnect and recovery. Native H.264 SDR/stereo first; unsupported formats must
   fail clearly. Keep Xbox and Steam identifiers distinct.
5. Linux CI, offline protocol/lifecycle fixtures, package licence/runtime validation
   and an actual Sunshine-PC/original-Ally checklist. No public CI credentials needed.

The common library is process-global and start/stop are not thread-safe. One owned
session must serialise those calls, keep C strings/context alive through cleanup,
prevent input after teardown and interrupt a pending start safely. A failed native
start already performs upstream stop/cleanup and must not be stopped a second time.
Native callbacks must never invoke stop themselves: termination events are queued
for the owner. Decode queue overload requests IDR recovery rather than discarding
arbitrary compressed reference frames. Video memory, event queues and network/XML
responses must remain bounded. No native upstream printf/URL/SDP log forwarding.

All copied native files have a checked SHA-256 inventory and preserved licence payloads,
verified by the packaging test suite. Server-control field/IV semantics were cross-checked
against Sunshine `src/nvhttp.cpp` on 2026-12-05 (research only, no Sunshine code copied).

No actual PC connection, Ally performance, power reduction or native provider
completion is claimed by this audit. Advanced image choices and interpolation
investigation follow the working PC integration; audio enhancement remains last.

## Integrated checkpoint

- Shared native decoder, source RTP timing, mailbox/pacer and GPU renderer; existing
  stereo Opus/audio output, including negotiated-duration packet-loss concealment.
- Exclusive controller output adapters preserve remapping, guide filtering and focus
  release; a write/read admission guard excludes late Xbox decoder/audio callbacks.
- Optional Library PC panel: numeric address keypad, PIN/cancel, saved hosts, current
  app list, launch/resume, 720p/1080p and 30/60 FPS/bitrate requests, reviewed local
  removal. No Microsoft login required; no idle host discovery/polling.
- PC queue/audio counters have separate labels. Xbox RTT/loss/REMB measurements and
  learned profiles are not repurposed as PC evidence. No display feedback fabricated.
- quick-xml 0.41.0 replaces the advisory-affected initial parser; element attributes,
  text, nesting and overall response size remain independently bounded.
- Linux foundation CI passed build, tests, packaging and smoke. Integrated CI and
  final AppImage/Flatpak validation remain required before v0.5.0.

Native readiness and completion are checked independently of bounded UI events. A
regression test discards every lifecycle notification and starts with a stale
Connected UI, then verifies failure recovery and return to Xbox. Hidden PC video
uses the existing visibility/one-second diagnostics gate instead of per-frame
dashboard redraws. Exact-head CI/package results are recorded by the release pipeline.
