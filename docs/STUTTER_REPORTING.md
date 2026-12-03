# Stutter reporting

The unreleased Phase One checkpoint keeps the 32 KB JSON cap. If compact JSON and
omission of older setup attempts are insufficient, float observations are rounded
to 0.001 units for encoding. All retained samples/events, integer counters and source
IDs remain exact/included; the source report snapshot is not mutated. The payload
can still be rejected rather than exceeding the cap for pathological metadata.

Available in v0.1.27. NexusOS keeps bounded local pipeline observations and can
submit them as **public GitHub Issues** in `amascaro08/NexusOS`, using your GitHub
account. Automatic submission is off by default. No scheduled review is configured;
ask Codex to review the repository's reports when you want investigation and fixes.

## Set up on the Ally

1. Update NexusOS. Open Settings → About & diagnostics → Set up GitHub reporting. Desktop Mode is
   convenient for the one-time browser and clipboard steps; the setup modal also has
   controller navigation, paste and an on-screen token keyboard.
2. Follow **Create a fine-grained GitHub token**. Select only the NexusOS repository,
   grant **Issues: Read and write**, and choose an expiry. Your account must have
   permission to select this repository. If GitHub does not offer it, use local
   export/manual issue submission until an appropriate account can configure it.
3. Paste the token into the password field and save. It is stored under
   `nexusos-diagnostics` in the OS credential store, separately from Xbox sign-in.
   Unlock the credential store in Desktop Mode if necessary. **Check saved credential**
   reads the store in the current session; it distinguishes a missing entry from a
   locked/unavailable wallet. No credential is read merely to display the dashboard.
   Never send a token screenshot or put a token in chat, issues, source or command arguments.

   If it was saved in Desktop Mode but Gaming Mode cannot access the wallet, return
   to Desktop Mode in the **same installation**, open setup and choose **Use saved
   token in Gaming Mode**. This explicitly copies the saved token to
   `reporting-auth/token` under the app data directory. The file is unencrypted but
   private to your OS user (directory `0700`, file `0600` on Linux/macOS), is read
   before the wallet, and is never included in diagnostics or automatic reports.
   **Save token on this device** provides the same option for a newly entered token.
   No file fallback happens automatically. **Save credential** uses the OS store
   and removes a previous device copy; **Remove credential** removes both stores
   (unlock the wallet if removal reports that it is unavailable).

   v0.1.31 enables native clipboard support, which earlier builds omitted.
   If the Gaming Mode clipboard is still unavailable, the saved-token copy avoids pasting
   again. A Linux Desktop Mode terminal also supports `nexusos --configure-github-reporting`
   (or run your AppImage with that flag). It requests hidden input using
   [systemd-ask-password](https://www.freedesktop.org/software/systemd/man/latest/systemd-ask-password.html)
   and saves the explicit device file; the token is never a shell argument.
   Use the same AppImage/Flatpak installation and OS user in both modes: Flatpak and
   native packages have different data directories. Terminal setup requires the
   helper to be available inside that installation; otherwise use in-app setup.
4. Enable **Automatically submit stutter reports** in About & diagnostics after reading the notice.
   Alternatively leave it off and use **Submit saved stutter report** explicitly.
   Saving a credential alone does not enable automatic uploads.

In the current released build a saved credential is not validated until an eligible report is submitted.
The consolidated Phase One update adds a separate authentication check as described below. The
status in setup reports session accessibility, storage, permission and upload results. A successful local check does not validate GitHub permissions. The initial
implementation is tested with a mock HTTP server; live GitHub/keyring and handheld
operation still need device validation.

GitHub documents the required fine-grained permission under
[Create an issue](https://docs.github.com/en/rest/issues/issues#create-an-issue).
NexusOS follows GitHub's [rate-limit/backoff guidance](https://docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api).

## Capture and review

- Play normally. Automatic detection observes decoder-input intervals and mailbox
  delivery gaps. Settings → About & diagnostics has a stutter threshold (50, 100 or 250 ms);
  detection also requires at least two requested frame intervals. Requested FPS is
  labelled as a preference, not a measured source/display rate.
- Mark a visible problem with **Mark a stutter** in the guide, or map that action to
  a paddle in controller settings. This records a local marker without forwarding a
  game button. Initial time waiting for the first video frame is not classified as
  a playback stutter.
- End the streaming session to make a report eligible for upload. Streaming pauses
  new uploads; an HTTP request already started while idle can take up to 15 seconds
  to finish. No report is synchronously posted by the media/render worker.
- **Preview stutter report** shows the current session's retained event context or
  the last report from this app run. **Save logs** includes the structured report in
  a manual local export, along with the existing sanitised logs. Raw logs are never
  attached to automatic issues. A successful upload links to repository issues;
  match the report ID in the issue body when checking for a duplicate.

## Data and measurement limits

The structured schema allows app version, OS/architecture, report ID,
Remote Play/cloud flag, requested FPS/decode/pacing/vsync options, dimensions,
relative session seconds, counters and numeric timing/sensor observations. It
excludes gamertag/account/console identifiers, game titles, IP/MAC/BSSID/SSID,
credentials, service error strings, screenshots, audio and raw application logs.

A session holds at most 30 one-Hz samples and 16 events. A copy of the bounded
context is retained through three seconds after the latest detected event, so a
long healthy tail does not erase it; ending earlier retains the available context.
Repeated/new events can replace the retained window. Continuous freezes can consume
several event slots. This is a bounded diagnostic summary, not a full session trace.

Fields separate decoder input, decoded availability before pacing and delivery to
the mailbox after pacing. GPU execution, frame age and render-completion upper-bound
estimates are included when available. Actual compositor/display feedback is
unavailable. Battery power/charge/AC and Wi-Fi signal/change counters reuse existing
platform snapshots (at most one refresh per five seconds); they can be stale or
unavailable and do not establish a battery saving or network root cause.

Evidence can indicate decoder rejection/overflow, pacer overflow or packet recovery.
It is labelled a possible contribution; missing evidence stays Unknown. Recovery
activity does not prove Wi-Fi congestion. Full RTP identity propagation, precise
end-to-end timing and Ally battery measurements remain on the evolution roadmap.

## Storage, retries and disabling

Only the latest report is cached in `stutter-reports/latest.json` below the NexusOS
application data directory, with attempt state and a separate `uploads.json` ledger.
Files are bounded and created with owner-only permissions on Unix. A new completed
session with events replaces the previous report, including an unsubmitted report.
Export anything you want to keep before starting another session. Preview uses
in-memory reports; **Submit saved stutter report** can use the persisted report after restart.

Attempts are capped at one per hour and three per rolling 24 hours, including manual
submission, with persisted server cooldowns. Restarting the app does not reset these
caps. From v0.1.28, the worker sleeps until commands or the actual retry deadline;
there is no periodic timer when no eligible report exists. No credential means local capture only. Known authentication/permission
rejections require correcting setup; throttling can retry after the cooldown.

Before a POST, the attempt is saved. A crash, network timeout or ambiguous server
failure leaves it marked attempted: NexusOS will not blindly retry and create a
second public issue. Check GitHub, then use the local export to submit manually if
needed. Invalid storage fails closed; export/back up local reports and remove the
`stutter-reports` directory with the app closed to recover from corrupt files.

Turn off automatic reporting to stop new automatic submissions. Use **Remove
credential** in setup to delete the token and disable automatic uploads. You can
also revoke it on GitHub. An already-started request can finish; disabling/removing
credentials does not delete reports already published. Manage those issues on
GitHub. Local capture remains bounded and available for manual export.

## Input timing additions in v0.1.31

Detailed stats and samples separate **packet assembly** (first observed RTP packet
to the currently received packet set becoming internally assemblable) from **ordered wait** (observed completion
to release behind earlier incomplete frames). Total jitter wait remains their sum.
A late prefix updates completion for the AU actually emitted; duplicates do not.
An internally complete received set does not prove that every sender packet arrived.
These are application/transport observations, not sender or NIC timestamps. The legacy
`assembly_gap_ms` sample key measures intervals between ordered AU releases; it is
not the new packet-assembly duration.

The report also contains the latest emitted AU and latest recorded decoder-input
sample: raw RTP timestamp, relative transport-clock milliseconds, decoder generation
and paired queue-wait/decode-call microseconds. A raw RTP timestamp can wrap and is
not a globally unique frame ID. Diagnostic overflow can omit newer samples; the count
is retained. Configuration-only calls have no picture identity.

At this historical input-only stage identity was not yet mapped to asynchronous output.
Version 0.1.37 adds verified native decoder/pacer/mailbox association where available;
actual display association remains unavailable. Do not treat an input ID or callback
age as evidence that a particular picture was presented. Missing new measurements in old cached reports
remain unavailable. Reports may use compact JSON to fit the existing 32 KB data cap;
the 30-sample/16-event retention bounds and typed privacy allowlist are unchanged.

## Output cadence evidence (0.1.36)

Reports add the latest numeric decoded/pacer/mailbox callback summary and per-sample
pacer evictions. Percentiles and silence describe those boundaries, never display
presentation. The latest summary is not an output timeline for every event. The same
32 KB limit, opt-in consent, redaction, upload caps and review-on-request policy apply.
See [measurement details](PERFORMANCE_INSTRUMENTATION.md).

Version 0.1.37 adds numeric verified source context (input ID, decoder generation, RTP
and observed transport times) plus mapped/unknown output counts to that latest summary.
These are not Xbox/account/network identifiers. Missing metadata remains unknown; older
reports deserialize with unknown source fields. No extra uploads or scheduling are added.

Version 0.1.38 adds mailbox acquisition/residence and CPU GPU-preparation observations,
plus the latest app-lifetime publication/acquisition/overwrite/clear/stale counters.
Counts distinguish intentional latest-frame overwrites from network loss. Queue submission
and display timing remain unavailable. New optional fields preserve older cached reports;
the same bounds, consent, upload limits and review-on-request policy apply.

## Manual submission and local fallback (0.1.39)

Preview opening confirms a captured report exists, not a successful upload. Submit now
shows an immediate toast and persistent Upload status directly below the button. After
disconnect it queues the same in-memory report used by Preview; during gameplay it queues
a current snapshot and defers credential access/upload until disconnect. Missing reports,
full/unavailable workers and blocked or previously attempted reports have explicit feedback.
A later capture of the same report preserves its attempted/blocked flags. Existing public
upload consent, private token storage, uncertain-POST protection and hourly/daily caps remain.

Save logs includes the validated bounded structured report from the current or last session,
without GitHub configuration. This is an explicit local diagnostic export; it is not an
automatic upload of raw logs. If an issue link does not appear, keep the visible status and
export for review. Never attach tokens. Reports are reviewed when requested, without a
scheduled reviewer. New optional clock/resolution fields preserve older cached reports and
the same typed privacy allowlist and 32 KB report cap.

Version 0.1.40 adds optional bounded connection setup history: four attempts, fixed numeric
milestones and outcomes, no account/network identifiers or raw errors. Public reports retain
the latest one-Hz sample; explicit Save logs also exports current history after disconnect.
Older cached reports without this field remain readable. Setup timestamps exclude earlier
authentication and first picture/display timing. Existing consent, rate caps and token storage
are unchanged. See PERFORMANCE_INSTRUMENTATION for field order and measurement limits.

Controller diagnostics in v0.1.40 retain fixed numeric sampler and transport readiness
fields. Button-sample counts include physical button activity even when forwarding is
unfocused; stick-only movement does not increment that counter. Enqueue acceptance is
not delivery or Xbox acknowledgement. If compact JSON would exceed 32 KB, only older
setup attempts are omitted (the omission count increases), preserving the latest attempt,
input observations and all bounded stutter samples/events. The saved source report and
separate explicit local setup-history export are unchanged. The cap is not increased.

## Authentication recovery (consolidated Phase One update, unreleased)

The existing local credential check only establishes storage accessibility. **Test GitHub
sign-in (no upload)** explicitly sends a read-only authentication request; it never creates
an issue and discards the account response body without retaining profile information.
GitHub documents that [Get the authenticated user](https://docs.github.com/en/rest/users/users#get-the-authenticated-user)
needs no extra fine-grained token permissions. Success authenticates the credential;
it does not establish Issues write permission for this repository.

Eligible submissions now perform that authentication check before recording a POST attempt.
A rejected authentication does not consume a public-upload attempt. Existing hourly/daily
POST caps, server cooldowns and uncertain-POST duplicate protection remain unchanged.
Gameplay defers the check; starting gameplay during a check defers the subsequent POST.
Manual authentication checks have a 30-second local cooldown and respect server cooldowns.

On HTTP 401, replace the expired, revoked or incorrect reporting token through setup,
select the NexusOS repository and Issues read/write permission, save it to your chosen
store, test GitHub sign-in, then submit. This is separate from Microsoft/Xbox sign-in.
GitHub describes [invalid credentials as HTTP 401](https://docs.github.com/en/rest/authentication/authenticating-to-the-rest-api).
On 403/404, check repository access/permissions and any server cooldown. No token should
be sent in chat, screenshots, logs or reports. Missing/unavailable storage still has an
explicit local-export fallback. Existing saved OS credentials remove an older device copy;
explicit device storage retains its documented priority and privacy protections.

Known rejection codes are retained numerically with pending reports so another Submit
shows actionable guidance instead of hiding the prior error. Correcting setup clears
that blocked rejection state, but never clears an uncertain or successful POST attempt.
Old saved state without a rejection field remains readable.
