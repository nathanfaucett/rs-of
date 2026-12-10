# 06: Qualify the Iroh WASM browser candidate

**What to build:** Prove or reject the existing Iroh WASM path as the single default browser transport by running the Chain SQL acceptance workflow between a real browser client and a native Peer.

**Blocked by:** 05 — Add Chain-room rendezvous and presence.

**Status:** ready-for-agent

- [ ] The browser candidate creates or restores a persistent Endpoint identity and independent Chain ACL without sending private keys to rendezvous.
- [ ] A real browser and native Peer complete mutual authenticated admission and SQL history exchange through the public Chain SDK.
- [ ] Offline edits and deletions converge, and restart preserves local identity, ACL, and SQL history.
- [ ] One-sided approval, wrong Chain identity, transcript substitution, and active-session revocation fail closed.
- [ ] Relayed browser-native connectivity and rendezvous loss during an established session have explicit results.
- [ ] Browser queued-byte, frame-size, pending-receive, and close behavior remain bounded and release pending work on failure.
- [ ] Success selects Iroh WASM as the default browser adapter and records the exact supported browser and relay configuration.
- [ ] Reproducible inability to meet a required acceptance check records the failing external behavior and triggers the WebRTC fallback instead of retaining two production browser stacks.
- [ ] Controlled loopback success is not reported as browser-native or WAN qualification.
