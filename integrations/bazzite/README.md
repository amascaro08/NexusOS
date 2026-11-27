# Bazzite integration

Everything NexusOS installs is user-local (`~/.local`, `~/.config`), so it survives
`rpm-ostree`/`bootc` updates and rollbacks untouched and never modifies the image.
Details, recovery and removal: [docs/BAZZITE_INTEGRATION.md](../../docs/BAZZITE_INTEGRATION.md).

Reference commit studied: ublue-os/bazzite `b42cdec64f91b8218ff710724099cce6245805e0`;
gamescope-session-plus (ChimeraOS/gamescope-session) `73d2da84ace7f41006a0f85bd2fdb19ef593a464`.
