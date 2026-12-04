# Local storage — v0.4

Introduced in v0.4.0. Settings → Storage inspects visible filesystem capacities
and recognised disk artwork on request. There is no periodic scan. Capacities refer
to filesystems/mount points and may share the same backing storage: do not sum them.
Flatpak sees only paths exposed to its sandbox, not an inventory of the whole host.

Artwork cleanup is an explicit review followed by confirmation. It only selects
ordinary files matching NexusOS's SHA-1 image/thumbnail names, with at most 4096
entries per inspection. It does not recurse or follow cache/entry symlinks. Unknown
files, settings, authentication, logs, capture files and directories are preserved.

The reviewed file size, modification time and Unix filesystem identity are checked
again before deletion. Changed/replaced files are skipped. Cache-root replacement
invalidates the plan. Tokens are one-use; a fresh review replaces the old one and a
stream start invalidates it, even after subsequently disconnecting. Cleanup checks
streaming and tracked local-game activity between files and stops on observed activity. Partially removed artwork is
regenerable; memory-resident artwork is retained and disk files may download again.

Removed file-data bytes are not a claim about physical space reclaimed (hard links,
compression and filesystem allocation can differ). Inspect again for current available
capacity or another bounded batch. Storage/recovery metadata is local and not uploaded.

Ally acceptance: inspect internal/home and an accessible mounted microSD, review/cancel
using B, then remove a small artwork batch while idle. Verify sign-in, settings, logs,
normal streaming and covers remain usable; new covers should download normally.
Filesystem visibility and controller acceptance still require actual Bazzite tests.
