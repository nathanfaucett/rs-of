# 01: Automatic browser retry

**What to build:** Recover transient SQL and filesystem failures through the existing SDK attachments. Keep local edits available and avoid new app controls. See the [spec](../spec.md).

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

Work status: resolved

- [x] Use bounded backoff with one active round per attachment. Coalesce wakeups and stop work on sign-out, detach, or loss of access.
- [x] Resolve uncertain SQL publication through the existing receipt path before retrying a write. Authorization and validation errors do not enter a rapid retry loop.
- [x] With a controlled clock, verify backoff and retirement. Against a real Node, interrupt SQL and file sync, recover connectivity without a local edit, and verify delivery.

## Comments

The implementation passed the SDK unit and browser tests, Storage client tests, package builds, Logger type checks, and Storage client generation. The real-Node Logger test verified that interrupted SQL and image sync recovered without another edit. The full Rust suite, Clippy, and CRAP checks were outside this verification.
