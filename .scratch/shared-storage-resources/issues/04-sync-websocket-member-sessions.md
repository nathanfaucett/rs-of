# 04: Sync WebSocket member sessions

Status: ready-for-agent
Work status: resolved

**What to build:** a member can synchronize the owner's SQL Resource over the Storage sync WebSocket with its own token. The session resolves the attach store ID through the resolver from ticket 03. The granted direction uses the effective role: a read-write member gets Bidirectional; a read-only member gets Pull only and is rejected on Push or Bidirectional with the existing abort reason. The mid-session authorization recheck re-resolves access, so a learned grant revocation or Resource deletion stops an open session at the next check. A non-member attach fails exactly like a wrong namespace today. The sync wire protocol, framing, and messages do not change.

**Blocked by:** 03 (Access resolver and SQL member access)

- [x] A read-write member attaches Bidirectional to the owner's Resource and exchanges history.
- [x] A read-only member attaches Pull only; Push and Bidirectional attach requests are rejected with the existing unauthorized abort reason.
- [x] The mid-session recheck re-resolves access, and a grant revoked during a session blocks later work in that session.
- [x] A member is denied after a learned Resource deletion tombstone.
- [x] A non-member attach is denied with the same abort reason as a wrong namespace.
- [x] The sync authorization test modules gain second-actor coverage for member Pull, member Bidirectional, read-only clamping, mid-session revocation, and non-member denial.
- [x] No change to sync framing, message types, or the wire protocol.

## Closeout

WebSocket tests cover history exchange, Pull-only access, non-member denial, and rechecks after grant removal or a tombstone. Framing did not change. Revocation applies when learned; it does not erase delivered copies.
