# 05. Sync native Replicas on macOS and Windows

Status: ready-for-agent

Blocked by: None (can start immediately)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Two native SQL Replicas converge on macOS and Windows as they do on Linux.

## Acceptance checks

- [ ] Linux keeps its unnamed temporary file. Other targets use one shared fallback.
- [ ] The stage file is private and bounded. It is removed after success and error. The next start removes a file left by process kill.
- [ ] Interrupted staging leaves the Replica unchanged.
- [ ] File identity and location checks keep their guarantees, or the database design records a difference.
- [ ] CI converges two Replicas after offline edits on Linux, macOS, and Windows.

## Scope and non-goals

Owns SQL staging in the database context. Coordinate with SQL sync tickets 04 and 05, which change the same code. Non-goals: the wire protocol and File System staging.

## Current evidence

SQL staging returns `Unsupported` on every target except Linux. CI uses only Ubuntu runners.
