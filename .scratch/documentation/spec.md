# Verified documentation for offline-first applications

Status: ready-for-agent
Work status: resolved

Milestone [M1 — Canonical foundation](../../docs/goal.md#m1--canonical-foundation). This work explains the M2 and M3 workflows without declaring either complete.

## Problem Statement

A new contributor cannot reliably tell what works today, which component owns a decision, or how to run a first example. Some guides contradict each other. Other components have no local instructions.

## Solution

Give readers one short path from the repository overview to a working example in each component. Keep detailed explanations in linked topic guides. Check these paths in CI.

## User Stories

1. As a User, I want to create and reopen a vault offline so I can start without an account.
2. As a User, I want to know when I authorize upload so I can control which vaults sync.
3. As a returning User, I want to restore a linked vault in a clean browser so I can verify recovery.
4. As an administrator, I want to distinguish Device approval, Resource access and Selection so I can configure replication.
5. As an operator, I want separate deployment instructions so I can start one composition and check readiness.
6. As an app developer, I want to choose the right persistence and sync interface so I can preserve offline use.
7. As a Rust developer, I want to see each crate's owner and supported entry point so I can avoid private internals.
8. As a package consumer, I want a tested example so I can recognize a successful result.
9. As a maintainer, I want CI to identify the document and failing example so I can correct drift.

## Implementation Decisions

- Review all project docs, including agent guidance, and every tracked README. Rebuild the inventory from tracked manifests and workspace membership. Include nested hosts, examples, services, binaries and internal crates. Explain any generated or third-party exclusions.
- Keep current support in the root overview, intended outcomes in the goal, ownership in the architecture and definitions in glossaries. Use generated OpenAPI, public declarations, source and observed behavior to check current claims. Link to authoritative references. Remove obsolete guidance and duplicate contract tables.
- Each README starts with purpose and intended reader. Give prerequisites, working directory, a minimal example, expected result, common tasks, limits, development checks and relevant links. Put the first success before detailed reference material. Use clear, short instructions.
- For internal components show a real caller and a focused check. For apps show a user task. For fixtures and configuration show safe use through a consumer. Keep examples local and use disposable data. Never require sibling checkouts or unpublished registry artifacts.
- Keep stable docs independent of tracker files and temporary reports. Record the contributor rules in stable guidance.

## Testing Decisions

The review inspected structure, links and selected contracts. It did not run every example or verify every API statement. The implementing agent owns both checks for existing and new material.

1. Trace every API and support claim to the current owner. Check features, exports, arguments, defaults, permissions, cleanup and failure behavior. Resolve conflicts or mark unsupported behavior explicitly.
2. From a clean checkout follow every documented procedure with its stated prerequisites. Run each runnable example and check the result. Exercise fragments in a minimal real consumer. Label illustrative diagrams and pseudocode. Use isolated local substitutes for destructive or external publication steps and document the limits.
3. Reuse existing doctests, package tests, browser acceptance and real service scenarios. Verify browser and sync claims at the application and service boundary. A successful compile alone cannot qualify a workflow.
4. Record per-document coverage, commands, environments, expected and actual outcomes, and unresolved gaps in CI or temporary evidence. Summarize results and blockers in ticket comments. Leave unverified acceptance items open.
5. Close only after all five tickets pass and a clean checkout reproduces the documented entry paths.

## Out of Scope

No changes to runtime behavior, public APIs, stored formats or wire protocols. No migrations, compatibility layers, new platform claims or releases. Track product defects separately.

## Further Notes

The initial inventory found 43 READMEs, 51 manifest directories without one and nine READMEs without fenced examples. These are starting observations. Inspect actual usability and refresh counts before implementation.

- [01 Product and architecture](issues/01-product.md)
- [02 Navigation and setup](issues/02-navigation.md)
- [03 Rust components](issues/03-rust.md)
- [04 Packages and apps](issues/04-apps.md)
- [05 CI and final verification](issues/05-verification.md)

## Comments
