# 10: Open the only vault after unlock

Status: ready-for-agent

Work status: resolved

Blocked by: 02

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User with one vault goes from the master password directly to the items or to the page they asked for.

## Acceptance checks

- [x] Unlock opens the vault when exactly one vault is available.
- [x] Two or more vaults still show the list.
- [x] Account restore, a password conflict, and a waiting invite still show their information.
- [x] Switch vault still lists vaults and creates new ones.
- [x] The web app and extension have the same behavior.

## Scope and evidence

While account restore runs, more vaults can appear. Do not open a vault until the list is final.

## Comments

- The unlock page opens the only vault after the list is final: sign-in restore ended, the account catalog loaded, and each account vault arrived. It reads the list again before it opens the vault.
- The list stays open after a failed account restore, for a password conflict, and while an invite waits. A new notice tells the User about the invite. An invite that waits for the owner also keeps the list open.
- The server health check no longer delays sign-in restore at startup.
- Evidence after the merge of tickets 04, 07, 15, 17 and 18: full offline suite (36 passed), full extension suite (30 passed), unit tests (353), lint, check, and `check:docs`. Devices suite: 14 passed, 1 failed (see below). `offline.spec.ts` covers one vault, two vaults, Switch vault, and return pages.
- Evidence before that merge, not run again: `sync.spec.ts` (3 passed) covers restore that adds vaults, a password conflict, and a second account. `extension-sync.spec.ts` passed.
- `test:share` failed two times before that merge. Its invite steps passed. It then stopped in the later step "the two Users write offline" ("Another SQL sync changed the publication journal"). Tickets 18 and 19 record the same failure without this change.
- "one invitation needs one local approval" in `devices.spec.ts` fails at "Device is blocked here". It also failed with the integration source without this change (2 of 2 runs).
- Not run: native-vault suite, Android, Firefox, WebKit, phone width and dark mode of the new invite notice.
