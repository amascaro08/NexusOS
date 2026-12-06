# Friends and achievements — v0.8, extended in v0.9

## v0.9 additions

* **Friend profiles**: gamercard (status, Gamerscore, bio from PeopleHub's `detail`
  decoration) and the friend's recent titles from TitleHub, compared with yours (shared
  titles first). Privacy settings can hide a friend's history; the page says so.
* **Playing now** on game pages, from presence already loaded.
* **Friends online notifications**: opt-in category (off by default). While on, the
  friend list refreshes every 3 minutes on the dashboard only (never while streaming).
  The first update after enabling is not announced. Do Not Disturb and gameplay rules
  apply as for other notifications.
* **Guide → Friends**: online friends plus the streamed cloud game's progress, recent
  unlocks and next (non-secret) achievements, requested only while that page is open.

## v0.8

The **Social** tab (between My Xbox and Library) shows the people you follow on Xbox
with their online status and what they are playing, and your recently played games
with achievement progress. Select a game to see its achievements: unlocked ones first
(newest first, with unlock date and Gamerscore), then the rest. Secret achievements
stay hidden until unlocked.

The same data appears where it is useful:

* **Home → Friends online**: a rail of online friends (hidden when nobody is online).
* **Game page → Achievements**: progress summary and a button to the full list, when
  the cloud catalogue links the game to its Xbox Live title.
* **Guide → Friends & achievements**: opens the Social tab while the stream keeps
  running; during a linked cloud game it opens that game's achievements directly.

## Privacy and network use

* Read-only. NexusOS never posts, messages, invites or changes your presence.
* Uses the Xbox Live web token NexusOS already holds for your profile and consoles;
  no extra sign-in or permission prompt.
* Loaded only while a screen that shows it is open: friends at most once a minute,
  achievement progress at most every two minutes. No background or in-stream polling.
* Kept in memory only and cleared on sign-out; nothing is written to disk or logs
  (failed responses are logged by status only, never their bodies).
* Turn it off in **Settings → Account → Show friends and achievements**; the Social
  tab then explains what it would load and offers to turn it back on.

## Endpoints

| Data | Endpoint | Contract |
| --- | --- | --- |
| Friends and presence | `peoplehub.xboxlive.com/users/me/people/social/decoration/presencedetail` | 5 |
| Recently played titles with progress | `titlehub.xboxlive.com/users/xuid(<xuid>)/titles/titlehistory/decoration/achievement,image` | 2 |
| Achievements of one title | `achievements.xboxlive.com/users/xuid(<xuid>)/achievements?titleId=<id>` | 2 |

These are the services the Xbox app uses; they are not officially documented and may
change. Identifiers are validated as numeric before they are placed in a URL.
Parsing and request headers are covered by unit tests with recorded-shape fixtures;
live-service behaviour still needs confirmation on real accounts.
