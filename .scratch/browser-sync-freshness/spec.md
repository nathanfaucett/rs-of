# Browser sync freshness and retry

Status: ready-for-agent

## Problem Statement

A signed-in browser can stay stale while open if another Device is the only writer. Local commit events report applied work. They do not signal remote writes. A failed filesystem round can also wait for another local or browser event.

## Solution

The SDK keeps an active, visible, signed-in app up to date without a manual sync control. It detects remote changes and retries transient failures. When the page returns to the foreground or reconnects, it checks for missed work.

## User Stories

1. As a User with two open Devices, I want edits from either Device to arrive without reloading the other.
2. As a User on an unstable network, I want sync to resume on its own while my local data stays usable.
3. As an application developer, I want the existing attachment call to handle wakeups and retries, so that I do not have to write a second scheduler.

## Implementation Decisions

- Keep existing Attachment start, local commit, reconnect, and visibility triggers. Add a low-cost remote change check or use an existing authorized notification if it provides the required scope. For a periodic check, start with at most one idle check per minute per active app session. Coalesce shared work where the existing APIs permit it. An unchanged check must not start full reconciliation or a file scan.
- Keep at most one active round per attachment. Use bounded backoff for transient errors and stop on sign-out, detach, or loss of access. Honor existing uncertain-publication resolution before retrying SQL writes. On return from a suspended page, perform a fresh check.
- Preserve SDK attachment calls and local data formats. If Storage needs a change signal contract, keep it scoped to authorized Resources and update generated contracts and clients together.

## Testing Decisions

- Extend the real-Node Logger and Password Manager browser tests. Keep the receiving page visible and idle. Change records and images from another browser. On the local test network, require the idle app to detect the change within one check interval and display the result within the ensuing successful round.
- Use SDK scheduler tests with a controlled clock for coalescing, idle cost, sign-out, backoff, and retry limits. In browser tests, interrupt exchange, restore connectivity without a local edit, and verify that pending data arrives. Verify that authorization or validation errors do not become rapid retry loops.

## Out of Scope

Background delivery while the app is closed, direct-peer scheduling, a durable browser event stream, and a named KV attachment API.

## Further Notes

Advances [M2](../../docs/goal.md#m2--single-node-encrypted-synchronization) and [M4](../../docs/goal.md#m4--additional-resource-and-client-support). Use the [Logger status contract](../logger-sync-status/spec.md). Qualify idle cost with [database capacity](../database-sync-capacity/spec.md) and [filesystem efficiency](../filesystem-sync-efficiency/spec.md) before enabling default wakeups.
