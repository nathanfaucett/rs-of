# 05: Verify convergence and transfer cost across both paths

Status: ready-for-agent

Work status: blocked

Blocked by: [03 Sync a local KV database between paired apps](03-direct-kv.md) and [04 Keep Logger and Password Manager sync independent](04-reference-apps.md)

Spec: [Independent Device Sync and Server Sync](../spec.md)

## What to build

Extend existing browser and local system suites. Exercise real signaling and Storage with isolated profiles. Keep qualification evidence in test results and tracker comments. Do not build a second sync engine or benchmark service.

## Acceptance checks

- [ ] Pair A with B and B with C. Close B and confirm A and C still exchange. Restart all profiles. Remove C while offline and verify that informed peers reject later transfers, including an in-flight stale attempt.
- [ ] Edit offline on both sides, restart, reconnect in different orders and verify SQL rows, KV values and tombstones, file metadata and bytes. Repeat after an interrupted large transfer and a signaling restart.
- [ ] Disable Storage on A and direct sync on C. Send changes A to B directly and B to C through Storage. Reverse the route. Repeat with both paths active on B and concurrent edits. Verify clean restore with A and B closed.
- [ ] Measure bytes and rounds for initial transfer, unchanged reconnect, one small edit and interrupted resume using the existing Logger photo corpus above 100 MiB. Assert no unchanged file body retransmission, duplicate effects or endless exchanges after convergence. Record peak memory and compare with the same fixture before changes.
- [ ] Run supported package checks, affected app suites and local composition. Record revisions, environments, failures and limits. Test separate networks where available and record blocked connectivity separately. Leave unrun acceptance open.

## Current evidence and limits

Current three-profile coverage includes membership propagation and removal. It does not establish mixed SQL, KV and file recovery. Mixed KV acceptance also requires the signed-in KV attachment from Storage-backed services 05. Run other cases independently.

## Comments
