# Database sync cost and capacity

Status: ready-for-agent

## Problem Statement

Service and application developers need to size SQL and KV Resources by retained history as well as visible data. Named browser SQL reconciliation can stage and check history, even when the visible edit is small. Bound SQL and KV sessions have different costs and must be measured separately.

## Solution

Measure the existing public sessions and publish practical capacity limits for the tested workloads. Use the results to remove the largest avoidable SQL reconciliation cost if it blocks the reference workflow. Keep validation and recovery guarantees in the owning facade.

## User Stories

1. As an application developer, I want to know how edit history affects sync cost, so that I can choose a suitable Resource size.
2. As a service operator, I want to tell whether a Resource hits a payload, memory, or time limit, so that I can diagnose a failed exchange.
3. As a Password Manager User, I want long-lived vaults to keep syncing, so that years of small edits do not prevent ordinary use.

## Implementation Decisions

- Characterize named browser SQL, bound SQL, and bound KV as separate cases. Reuse the existing owner and service seams. Include cold restore, no changes, one small edit after substantial history growth, and independent offline edits.
- Measure retained bytes, encoded exchange bytes, stage size, process or browser peak memory, and completion time. Include tombstones in growth workloads and distinguish history payload limits from decoded memory. Publish a reproducible fixture and observed bounds for the tested configuration.
- Keep the common SDK call. Preserve coherent snapshots, app validation, compare publication, and exact receipt recovery. Reuse existing incremental owner logic where the same guarantees apply. If current costs meet the target, close this spec with evidence and supported limits. Use the measured bottleneck to scope any larger redesign.
- Expect no format, API, or wire change for the baseline. A measured fix that needs a contract break must specify the clean cutover and how current User data stays recoverable before implementation.

## Testing Decisions

- Use the browser SQL and real-Node Password Manager tests for named sync. Use public bound-session tests and the Storage native process tests for SQL and KV. Record the limit hit and the observable outcome for a store near and beyond the supported bound.
- Record a repeatable before-and-after workload. If a fix ships, show lower cost on the identified path, unchanged staged validation and receipt behavior, and successful restore after reconnect. On a limit failure, local data stays usable and the caller receives the actual failure category.

## Out of Scope

An engine replacement, a general benchmark service, raising limits to hide a bottleneck, and a new history pruning or receipt retirement policy. File transfer costs are in the [filesystem efficiency spec](../filesystem-sync-efficiency/spec.md).

## Further Notes

Advances [M2](../../docs/goal.md#m2--single-node-encrypted-synchronization) and [M4](../../docs/goal.md#m4--additional-resource-and-client-support). Reuse the [public limit and publication checks](../storage-library-service-parity/issues/09-sync-limit-recovery-enforcement.md).
