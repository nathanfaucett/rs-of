# 01: Unlock multiple local vaults once

**What to build:** A local-only User unlocks Password Manager once, creates or opens multiple vaults, and switches between them without another password prompt. Lock applies to the whole session, not just the selected vault. See the [spec](../spec.md).

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent
**Work status:** resolved

- [x] In the web app, create two vaults and switch between them with one unlock, without sign-in or a network connection. Each vault keeps its own items. No password prompt occurs when creating or selecting the second vault in the unlocked session.
- [x] Manual lock and inactivity expiry clear the session and decrypted view, discard unsaved secret drafts, and require the password before any vault opens again. In-flight requests cannot reveal secrets after lock. Writes already committed can remain.
- [x] The same inactivity deadline applies across vaults. Status checks and background sync do not extend it.
- [x] A page reload starts locked. Re-entering the password opens both retained vaults offline without sign-in.
- [x] Offline browser acceptance covers the unlock, vault switch, and lock flow.
