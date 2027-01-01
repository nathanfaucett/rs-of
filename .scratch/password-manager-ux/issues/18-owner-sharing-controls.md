# 18: Make sharing clear for the owner

Status: ready-for-agent

Work status: resolved

Blocked by: 16

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

An owner can invite a person with the sharing ID that the person copied from Settings, correct a failed invite, and confirm before a revoke.

## Acceptance checks

- [x] A signed-in User can see and copy their own sharing ID.
- [x] The invite form says where to get the other person's ID.
- [x] A failed invite keeps the input and shows the error at the field.
- [x] Revoke asks for confirmation. It says that the member keeps the copy they already have.
- [x] A real-Node sharing test covers invite failure, success, and revoke.

## Scope and evidence

The account subject is the sharing ID. No contract change is needed. Email invites are out of scope.

## Comments

- **Settings → Sharing** shows **Your sharing ID** with a copy button to each signed-in User. No open vault is necessary.
- The invite form tells the owner where the other person finds their ID. A failed invite keeps the input, shows the error at the field, and moves focus there.
- **Revoke** opens a confirmation. It shows the sharing ID and says that the person keeps the copy they already have. Cancel returns focus to **Revoke**. A confirmed revoke moves focus to the member row. The shared `Dialog` and `ConfirmDialog` have a new optional `finalFocus` for this.
- Also fixed: a refresh during a revoke removed the member row for a moment, and a failed refresh after a sent invite looked like a failed invite. Unit tests cover both.
- The server accepts a sharing ID that does not exist, and the app cannot check it without a contract change. The README tells the owner to check the ID.
- Evidence: `test:share` uses a real Node. It copies both IDs, fails two invites (own ID and duplicate), cancels and confirms a revoke, and sends an invite that the member then opens. It checks phone and desktop widths in light and dark mode. All of these steps passed.
- After the final merge, `test:share` passed in full. An earlier run passed all ticket steps and then stopped in the later step "merge the two Users' offline writes" ("Another SQL sync changed the publication journal"). Ticket 19 records the same intermittent failure without this change.
- After the final merge, three `test:offline` tests passed: every route offline, unlock after an offline reload, and the Settings sections. The other offline tests were not run.
- Not run: `test:sync`, `test:extension`, `test:extension-sync`, `test:native-vault`, `test:devices`, and the logger browser suites.
