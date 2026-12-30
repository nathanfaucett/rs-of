# 04. Run native SQL sync on every client OS

Status: ready-for-agent

Blocked by: None (can start immediately)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a native Replica stage and apply sync history on Linux, macOS, Windows, Android, and iOS.

## Acceptance checks

- [ ] Each OS has a staging file that is private to the app, bounded, and removed after normal exit, error, and process kill.
- [ ] Linux keeps `O_TMPFILE`. Other targets use one shared fallback, not one implementation for each OS.
- [ ] Interrupted staging leaves the Replica unchanged. Restart removes any leftover stage file.
- [ ] Two native Replicas converge after offline edits on Linux, macOS, and Windows in CI.
- [ ] The same exchange passes in an Android emulator and an iOS simulator.
- [ ] File identity and location checks keep their current guarantees, or `db/design.md` records the difference for an OS.

## Scope and non-goals

Owns `db/sql-history` and `db/btree-redb`. Coordinate with SQL sync tickets 04 and 05, which change the same staging code. Non-goals: the wire protocol and File System staging.

## Current evidence

`FileSyncStageFactory` and `dedicated_stage_directory` return `Unsupported` when `target_os` is not `linux`. Android reports `target_os = "android"`. CI runs only on Ubuntu.
