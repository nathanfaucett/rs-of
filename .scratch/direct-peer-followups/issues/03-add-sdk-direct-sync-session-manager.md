# 03: Add SDK direct-sync session manager

**What to build:** The application SDK exposes a direct-sync session so applications stop orchestrating room lifecycle themselves. The application starts a session with a signaling URL, Room ID, transport scope, and an owner callback that receives each opened transport. The SDK owns room join and reconnect with backoff, online-event wakeups, at most one attempt per approved peer at a time, listener-versus-opener role choice by public-key order, cancelation of obsolete opens, and a status surface the application can render. Room joining moves behind the SDK: applications no longer import the signaling client directly. The manager never selects a store, derives a scope from Room membership, or interprets history; the owner callback hands each transport to an existing owner interface such as the validated SQL replica workflow. The session consumes the existing approvals interface, so it does not wait on the peer store. Direct sync and signed-in Storage stay separate modes with no fallback. No application changes in this ticket.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

Work status: resolved

- [x] The SDK public interface starts, statuses, and stops a direct-sync session from caller-supplied scope and an owner transport callback
- [x] The session joins the Room, reconnects with backoff after room loss, and wakes on online events
- [x] At most one attempt per approved peer runs at a time; obsolete opens are canceled and late results are closed rather than returned as current
- [x] Simultaneous opens resolve by public-key order; each transport still requires mutual approval before WebRTC
- [x] Approval removal cancels pending opens and active sessions for that key without waiting for the peer or signaling
- [x] The owner callback receives each admitted transport; the SDK never opens a store or derives scope from Room membership
- [x] Applications no longer need to import the signaling client for direct sync
- [x] SDK-level browser tests with real DataChannels and the real signaling server cover reconnect, wakeups, single-attempt, cancelation, and handoff; the applications are unchanged
