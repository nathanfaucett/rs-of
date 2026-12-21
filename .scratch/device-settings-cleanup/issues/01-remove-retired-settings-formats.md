# 01: Remove retired Devices settings formats

**Status:** ready-for-agent

**Work status:** resolved

**Outcome:** Logger and Password Manager show a shorter Devices screen and run one supported settings path each.

**Scope:** Remove automatic rewrites of old signaling endpoints, unused shared copy overrides, and support for retired binding records. Reject invalid bindings without clearing them or enabling a different sync mode.

**Non-goals:** Do not change current stored records, wire scopes, data, approvals, or Room consent. Do not add a migration.

**Dependencies:** None. This supports [M3](../../../docs/goal.md#m3--two-device-offline-use-and-administration).

**Acceptance:** Current settings load and save. Old Logger records do not start Storage sync. Both apps can pair separate browser profiles and synchronize over the current Room format.

**Qualification limits:** The Devices browser suites use loopback. They do not qualify WAN or native sync. Signed-in Storage process tests were outside this cleanup.
