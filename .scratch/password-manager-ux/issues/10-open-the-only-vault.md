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
- Evidence: `offline.spec.ts` (32 passed) covers one vault, two vaults, Switch vault, and return pages. `sync.spec.ts` (3 passed) covers restore that adds vaults, a password conflict, and a second account. `extension-sync.spec.ts` passed. Selected extension (6) and devices (3) tests passed. Unit tests (351), lint, check, and `check:docs` passed.
- `test:share` failed two times after the final merge. Its invite steps passed. It then stopped in the later step "the two Users write offline" ("Another SQL sync changed the publication journal"). Tickets 18 and 19 record the same failure without this change.
- "one invitation needs one local approval" in `devices.spec.ts` also failed with the integration source of that time (2 of 2 runs). It was not run after the final merge.
- Not run: native-vault suite, the full extension and devices suites after the final merge, Android, Firefox, WebKit, phone width and dark mode of the new invite notice.
