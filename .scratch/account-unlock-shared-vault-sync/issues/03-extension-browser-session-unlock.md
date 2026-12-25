# 03: Keep the extension unlocked across worker restarts

**What to build:** A Chrome extension User can close the popup or restart the extension worker without losing an unexpired unlock. Lock remains effective across worker restarts. See the [spec](../spec.md).

**Blocked by:** [01: Unlock multiple local vaults once](01-local-multi-vault-unlock.md).

**Status:** ready-for-agent

**Work status:** Resolved

- [x] **Browser session** survives closing the popup and stopping the real Chromium extension worker. Reopening the popup in the same browser session does not prompt for the password.
- [x] Timed mode resumes after a worker restart before the deadline. If the deadline passed while the worker was stopped, the first secret request fails closed, even if an alarm was late. Passive status checks do not extend the deadline.
- [x] Manual lock and a full browser restart require the password again. A stale fill or save request cannot release credentials or restore an ended unlock.
- [x] The resume capability and deadline are kept in trusted `chrome.storage.session`, not in durable storage or content scripts. The extension does not retain the master password.
- [x] Extension acceptance exercises popup close, real worker stop, expiry, manual lock, and browser restart.
