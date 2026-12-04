# Bazzite deployment visibility

Settings → Updates separates NexusOS AppImage updates from Bazzite system status.
**Inspect Bazzite deployments** makes a read-only `rpm-ostree status --json` request
on a detected atomic Bazzite host. It shows reported versions, the unique booted
entry, explicit staged/pinned flags and any cached update version. Other unbooted
entries are called saved deployments: their presence alone is not proof that an
update or rollback is safe. Cached metadata is not a fresh remote availability check.

The query runs only on request while gaming is idle, with an eight-second deadline,
private file-backed capture and a 1 MiB parsed response limit. Only typed public
version/flag fields enter the UI; origins, package lists and raw command output are
not retained in settings or diagnostics. Missing host access, unsupported backend,
invalid JSON and ambiguous booted state are reported as unavailable.

Use Bazzite's installed updater for actual system upgrades and rollback. Native
progress/cancellation and backend-specific remote availability checks are follow-ups;
NexusOS does not currently stage an OS update, change channels, rebase or reboot from
this panel. Existing OS startup/boot-menu recovery remains available. Flatpak cannot
assume host access and does not shell out through an unrestricted host escape.

Test: compare shown running/staged versions with the installed Bazzite updater; after
an OS update performed there, inspect again to see reported staged state, then reboot
at a convenient time and re-inspect. An absent cached update must never say up to date.

References: [Bazzite update documentation](https://docs.bazzite.gg/Installing_and_Managing_Software/Updates_Rollbacks_and_Rebasing/),
[rpm-ostree administrator handbook](https://coreos.github.io/rpm-ostree/administrator-handbook/).
