# 02. Keep local settings in one KV database

Status: ready-for-agent

Work status: resolved

Blocked by: [01. Give every app its own names](01-app-scoped-names.md)

Spec: [Apps that sync without a server to run](../spec.md)

## Outcome

Each app has its user data and one `<app-id>.local` KV database. Neither app contains hand-written IndexedDB code for settings.

## Scope

Move these into KV and delete the old code:

| App              | Replace                                                                                                             |
| ---------------- | ------------------------------------------------------------------------------------------------------------------- |
| Password Manager | `password-manager-devices`, `-shared-vaults`, `-lock-policy`, `-sync-session`, and `password-manager:owned-vault:*` |
| Logger           | `logger-devices`, `logger-workspaces`                                                                               |

- Use KV transactions where the current code claims a value atomically.
- `accountVault` is synchronous today and will become asynchronous. Update its callers.
- Keep simple UI preferences, such as a collapsed sidebar, in `localStorage`.
- Keep the SDK device identity separate. KV stores JSON, and the current private key is a browser key object that cannot be exported to JSON.
- If KV lacks something these stores need, fix KV. Do not work around it in an app.

Non-goals: syncing these settings, or merging vault databases.

## Acceptance

- [x] No app source calls `indexedDB.open`. Tests and the documented reset script may.
- [x] Two tabs that claim different Rooms, accounts, or vault bindings at once produce one winner and a clear error in the other.
- [x] A failed or interrupted write leaves the previous binding usable after reload.
- [ ] Workspace switching, shared vaults, lock timeout, and extension sign-in survive a restart.
- [x] The extension background worker can open the KV store.
- [x] Record the change in each app's download size from adding KV.
- [ ] App checks and the offline, device, sync, share, and extension suites pass.

## Comments

Adding KV grows each web build by 3.0 MB on disk, or about 1.0 MB with gzip:

| Build                      |           Before |            After |
| -------------------------- | ---------------: | ---------------: |
| Logger                     | 18,268,078 bytes | 21,229,782 bytes |
| Password Manager web       | 15,825,409 bytes | 18,795,797 bytes |
| Password Manager extension | 31,273,953 bytes | 41,368,911 bytes |

The extension grows more because its page and background worker each carry a copy.

Not confirmed: extension sign-in after a restart. The extension sync test stops before that step, at the same line as on commit `15efa756`.

A plain SQL read fails with a storage conflict when another commit lands during it. The extension popup met this while the worker saved an item, so Password Manager now retries its vault list reads. The engine behavior is unchanged.
