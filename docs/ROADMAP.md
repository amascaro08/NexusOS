# Roadmap

| Milestone | Scope | State |
| --- | --- | --- |
| 0 — Research & architecture | reference repos, licences, protocol notes, ADRs, workspace, CI, first build | ✅ done |
| 1 — Authentication | sign-in, Xbox tokens, secure storage, profile, console discovery, cloud catalogue | ✅ implemented · awaiting live validation |
| 2 — Remote Play PoC | connect to a physical Xbox, video/audio/input, clean disconnect, AppImage | ✅ implemented · awaiting hardware validation |
| 3 — Cloud Gaming | catalogue, launch, queue, errors, shared engine | ✅ implemented · awaiting live validation |
| 4 — Complete dashboard | Home, Cloud, My Xbox, details, search, favourites, recents, guide, settings | ✅ implemented |
| 5 — Performance & reliability | VA-API (done), profiles (done), diagnostics (done), rumble (done), **zero-copy DMA-BUF**, **suspend/resume**, battery measurements | 🚧 |
| 6 — Bazzite integration | desktop install, Steam shortcut, hardware integration, optional session, recovery | ✅ implemented · awaiting hardware validation |
| 7 — Production release | hardware-validated v1.0, security review, docs, licence audit | ⏳ after validation |

## Maintenance

* Replace `chrono` (unmaintained, RUSTSEC-2026-0543) with `jiff`.

## After 1.0

* Library providers: Steam (installed games via `steam://rungameid`), Heroic (Epic/GOG),
  emulators (EmulationStation/ES-DE launch), each behind `providers::LibraryProvider`.
* Locally installed PC Game Pass titles (explicitly out of scope for the initial release).
* Achievements and friends (Xbox Live social APIs).
* Display refresh-rate selection inside gamescope; per-game performance profiles.
* Localisation of the NexusOS dashboard strings.
