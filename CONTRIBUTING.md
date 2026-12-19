# Contributing to NexusOS

Thanks for helping. NexusOS is a personal project shared with the community, so the
quickest way to help is often a good report.

## Reporting a problem

1. Right after it happens, open **Settings › About & diagnostics › Save logs**. The file
   lands in your Downloads folder with sign-in details and network names removed.
2. Open a [problem report](https://github.com/amascaro08/NexusOS/issues/new?template=bug_report.yml),
   say what you did and what you expected, and attach the file.

Security problems go privately: see [docs/SECURITY.md](docs/SECURITY.md).

## Trying it on another device

The maintainer tests on an original ROG Ally. If you run NexusOS on a Steam Deck,
Legion Go, Ally X or a desktop PC, a [device report](https://github.com/amascaro08/NexusOS/issues/new?template=device_report.yml)
is very useful, even when everything works.

## Changing the code

* Build and test steps are in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). On Bazzite,
  build inside a distrobox.
* Before a pull request: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace --all-targets`.
* Keep changes small and say how you tested them, and on which device.
* User-visible changes get a line in [CHANGELOG.md](CHANGELOG.md).
* New streaming behaviour that could make things worse should be opt-in, or easy to turn
  off in Settings.
* NexusOS is GPL-3.0-only. Code you add must be compatible, and third-party code needs an
  entry in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Not in scope

NexusOS uses Microsoft's streaming services as a normal signed-in client. Changes that get
around subscriptions, region locks or account checks won't be accepted.
