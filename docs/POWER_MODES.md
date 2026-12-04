# Streaming power modes — v0.4 work in progress

Not part of released v0.3.6. Hardware acceptance is pending.

Settings → Power & appearance offers four explicit streaming modes when valid
steamos-manager power limits are reported. **Manual power settings** remains the
default and preserves the existing power-profile/TDP preferences. Mode changes are
launch-scoped: disconnect before selecting another. No helper installation or root
access is needed. Unsupported controls are not presented as working choices.

| Mode | Requested APU limit |
| --- | --- |
| Performance | 25 W, clamped to the advertised range |
| Balanced | 15 W, clamped to the advertised range |
| Endurance | 10 W, clamped to the advertised range |
| Adaptive (experimental) | Observe the current setup, then conditionally trial smaller limits |

These are processor limits, **not total battery draw**. They do not change the
selected streaming resolution, bitrate ceiling, source frame rate, FSR, decoding,
pacing or display settings. Fixed modes are explicit trade-offs, not promises of
equal playback at every limit. Existing quality profiles remain independent.
The prior power limit is restored at stream end/exit if NexusOS still owns it and
the system service remains available; an externally changed limit is preserved.

## Adaptive policy

Adaptive is experimental, opt-in and streaming-only, not a local-PC-game optimiser.
It aims to find lower power without sacrificing observed playback. It cannot promise
the best possible quality/performance or longer battery life on untested hardware.

A trial requires known unplugged discharge, valid hardware limits, fresh load/battery
readings, a stable 60-second discharge observation and at least 60 seconds of healthy
playback. CPU busy must be below 50%, AMD GPU busy below 55%, CPU pressure below 5%,
and the highest reported thermal zone below 80°C. These are system observations, not
per-process usage or proof of throttling. Missing evidence prevents a reduction.

Independent decoded, mailbox-publication and GPU-preparation cadence must be at
least 90% of requested FPS, with callback silence no greater than 100 ms. Decoder
and queue wait must have actual timing samples below their conservative frame-budget
limits. Recovery/drop/error counters must remain unchanged and keyframe recovery
must be inactive. These are **not actual displayed FPS or input latency**.

A trial requests one watt less, never below the greater of 7 W and the advertised
minimum. A matching successful control acknowledgement and reported effective cap
are required; numeric coincidence with an external setting is insufficient. Expired
queued reductions are rejected. At least 65 seconds of post-acknowledgement playback
and a fresh stable battery window are observed before keeping a change. Recent draw
must decrease by both 0.3 W and 3% of baseline. This is observational evidence, not a
controlled measurement or causal proof of savings; battery sensor noise may matter.

Accepted trials have a 90-second cooldown and another qualification period. At most
three reductions are attempted per session. Lack of improvement, worsening conditions,
failed controls or lost evidence stops further trials. Conditional restoration only
raises a cap NexusOS knows it changed; the worker rechecks ownership, advertised
limits and fresh thermal evidence before an adaptive increase. Hot/unknown thermal
state or external power changes prevent an automatic increase. Firmware protection
and existing hardware daemons retain control.

Local menus change the rendering workload. Opening Guide, Home-over-stream or
advanced Settings resets the battery window and pauses qualification. An interrupted
trial is cancelled and further trials stop for that session. An already accepted cap
can resume monitoring after a short renderer warmup. Returning to gameplay starts a
fresh observation window. Reconnects/decoder-size changes invalidate quality evidence.
Suspend restores owned power and resets observation; a fresh session observes again.
The last explanation remains available after disconnect; numeric power requests are
logged without account/network identifiers. Battery samples are not persisted/uploaded.

Saved observation comparisons do not record dynamic power trajectories or measure
battery savings. Use Manual or a matched fixed mode for repeatable comparisons, and
keep actual power/brightness/refresh/audio/workload conditions matched yourself.

## Original ROG Ally tests

1. First compare Manual with v0.3.6 on home Wi-Fi and hotspot. Verify controls, FSR,
   guide, audio and suspend/reconnect; keep the controller attached to the Xbox off
   during Remote Play input comparisons if it competes with the remote controller.
2. While disconnected, select each supported fixed mode. Start a stream, check the
   **effective** APU limit, preserve the same quality settings and note actual battery
   draw separately. End the stream and confirm restoration. Repeat on AC and battery.
3. Select Adaptive on battery with a steady game scene. Keep local menus closed;
   detailed streaming stats can remain visible. Allow several minutes. Check why it
   is observing, requesting, keeping, restoring or declining a trial. Unsupported
   sensors or irregular/30-FPS output may correctly prevent any reduction.
4. Test Guide/Home interruption, reconnect and suspend. Check no old trial resumes
   blindly. Change the cap externally during a trial if your supported system tool
   allows it; NexusOS must preserve that override. Do not force overheating or faults.
5. Record settings, scene, brightness, refresh, elapsed time, Wh/percentage used and
   marked stutters. A one-watt lower APU cap does not itself demonstrate battery savings.

Rollback: disconnect, choose Manual, then use the existing build chooser or independent
recovery. No original Ally efficiency, smoothness or latency gain has been measured.
