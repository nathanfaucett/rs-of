# Database sync cost and capacity

Status: ready-for-agent
Work status: resolved

## Problem Statement

Service and application developers need to size SQL and KV Resources by retained history as well as visible data. Bound SQL and KV sessions have different costs and must be measured separately.

## Solution

Measure the existing public sessions and publish practical capacity limits for the tested workloads.

## User Stories

1. As an application developer, I want to know how edit history affects sync cost, so that I can choose a suitable Resource size.
2. As a service operator, I want to tell whether a Resource hits a payload, memory, or time limit, so that I can diagnose a failed exchange.

## Implementation Decisions

- Measure bound SQL and KV separately. Reuse the existing owner and service seams. Include cold restore, no changes, one small edit after substantial history growth, and independent offline edits.
- Measure retained bytes, encoded exchange bytes, stage size, process or browser peak memory, and completion time. Include tombstones in growth workloads and distinguish history payload limits from decoded memory. Publish a reproducible fixture and observed bounds for the tested configuration.
- No format, API, or wire change is required.

## Testing Decisions

- Use public bound-session tests and the Storage native process tests for SQL and KV. Record the limit hit and the observable outcome for a store near and beyond the supported bound.

## Out of Scope

Named browser SQL, an engine replacement, a general benchmark service, raising limits to hide a bottleneck, and a new history pruning or receipt retirement policy. File transfer costs are in the [filesystem efficiency spec](../filesystem-sync-efficiency/spec.md).

## Further Notes

Advances [M4](../../docs/goal.md#m4--additional-resource-and-client-support). Reuse the [public limit and publication checks](../storage-library-service-parity/issues/09-sync-limit-recovery-enforcement.md).
