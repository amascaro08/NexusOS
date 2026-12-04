# Battery measurements

Implemented in v0.3.6. Open **Settings → System → Battery measurements**.
The panel is passive and local. It does not select a power profile, set TDP, adjust
brightness, change streaming quality or perform automatic optimisation.

## Readings and estimates

The existing platform worker reads the battery on its five-second poll; no new
worker or timer is added. A fixed 13-reading window must span at least 60 seconds,
with accepted readings at least five seconds apart. Extra refreshes cannot accelerate
collection. A gap over 12.5 seconds, clock reversal or energy discontinuity restarts
collection. Kernel/firmware values may themselves be cached or averaged: fresh here
means a new software read, not an independently verified physical sample.

The recent watt value is a time-weighted mean of battery discharge sensor readings.
The panel also shows their minimum/maximum. Only a known unplugged, discharging
battery with finite positive power can produce an estimate. If the range exceeds
20% of the mean, the recent measured draw remains visible but no runtime prediction
is offered. Stable draw does not establish statistical confidence or future workload.

Reported remaining energy comes from `energy_now`, less `energy_empty` when reported
(otherwise zero). Units follow the [Linux power-supply ABI](https://docs.kernel.org/power/power_supply_class.html):
energy is converted from µWh to Wh. A reported `energy_full` is checked for consistency.
Malformed values, negative usable energy and values over 10,000 Wh are rejected.
Percentage, design capacity and charge values are never substituted for energy.

Estimated remaining use is reported usable Wh divided by recent watts. Only finite
estimates up to 24 hours are shown, rounded down to whole minutes; under one minute
is labelled explicitly. Unsupported energy reporting means **no estimate**, even
when discharge watts are available. Battery wear, reserve, workload, temperature
and firmware reporting can all affect actual remaining use.

Charging power magnitude is not battery-powered device draw. APU TDP is a processor
power limit and is not total battery discharge. These readings do not measure
individual component power, wall power or battery-life savings.

## Reset and freshness

Readings older than 15 seconds hide cached discharge/energy/runtime details. Reset
battery measurement clears the rolling window only. Stream start/stop, suspend/resume
and NexusOS power, brightness, refresh and audio changes also invalidate the window.
Reset publication guards prevent an in-flight normal refresh restoring the old
estimate. Collection restarts once new readings arrive. Changes made outside NexusOS
are detected only where sensor changes or gaps reveal them; they are not all known.

Measurements are kept in bounded memory and discarded on exit. They are not added
to saved observation history, comparisons, diagnostic export or GitHub reports.
Existing saved formats and settings remain unchanged. No new permissions are required.

## Original ROG Ally acceptance

1. Unplug, keep brightness, refresh, volume and workload steady, then wait at least
   70 seconds. Check discharge W, sample progress, recent range and, if supported,
   reported energy and estimated use. Record actual battery percentage/Wh and elapsed
   time separately; a plausible estimate is not proof of accuracy or improved battery life.
2. For streaming measurements, keep the stream active: Guide → Home → Settings →
   System. Disconnecting starts a new workload window. Compare matched scenes/settings.
3. Plug in: the runtime estimate should disappear after the next fresh reading and
   charging watts must not be shown as discharge. Unplug and collect a new window.
4. Reset via controller, change brightness/power/volume, then suspend/resume. Old
   estimates should clear and collection restart. Variable draw may prevent estimates.
5. Confirm normal home/hotspot Remote Play, Cloud Gaming, guide and controls. Missing
   energy or unknown AC state legitimately prevents runtime estimation.

Synthetic model/UI tests are not physical battery measurements. Original Ally sensor
support, estimate accuracy and battery savings remain unverified. Roll back through
Settings → Updates → Choose another build → v0.3.5; no data migration is required.
