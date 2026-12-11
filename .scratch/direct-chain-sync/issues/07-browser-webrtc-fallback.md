# 07: Implement the WebRTC browser fallback, if selected

**What to build:** If the Iroh WASM candidate fails its selection gate, provide the single default browser transport with authenticated WebRTC DataChannels and use the existing Chain rendezvous path for SDP and ICE exchange.

**Blocked by:** 06 — Qualify the Iroh WASM browser candidate, only when that candidate is rejected.

**Status:** ready-for-agent

**Work status:** resolved

WebRTC is the selected Direct Chain browser transport. The browser feature remains opt-in.

- [x] Rendezvous carries bounded SDP offers, answers, and ICE candidates using glare-safe negotiation without carrying application history or ACL state.
- [x] Signed session authentication binds both Endpoint public keys, the Chain UUID, fresh nonces, and the DTLS/SDP transcript before application data exchange.
- [x] A signaling intermediary cannot substitute an unapproved Endpoint key or replay an old acceptance.
- [x] Reliable ordered DataChannels adapt the same canonical SQL history frames used by other transports.
- [x] Fragmentation, reassembly, message-size checks, queued-byte limits, and backpressure prevent unbounded browser memory use.
- [x] Deterministic SQL roles and per-data-store session gates survive simultaneous offers and reconnects.
- [x] Browser-native SQL restore and offline merge pass the external transport gate’s SQL workflow.
- [x] TURN-only connectivity, rendezvous loss during an established session, restart, and active-session revocation have explicit passing evidence.
- [x] Iroh WASM is not retained as a second production browser synchronization stack after WebRTC selection.

## Increment: signaling only

The existing rendezvous router now has `POST /chain-rendezvous/webrtc/v1`.
The lower Endpoint key offers and the higher key answers. Each attempt has a
random UUID and a single bounded SDP pair. ICE is non-trickle: a caller gathers
candidates before it publishes. An overlapping offer cannot replace a live one.
The attempt expires after the configured presence TTL or 30 seconds, whichever
is shorter. Expiry permits a fresh attempt without any persisted state.

Writes reuse the one-use challenge from `/chain-rendezvous/v1`. The signature
covers the Chain UUID, writer and recipient keys, challenge, attempt UUID,
message kind, and exact UTF-8 SDP. This verifies writes at an honest service;
it does **not** bind a DTLS connection to a Chain Endpoint or make the service an
admission authority. Lookup returns a public, untrusted setup hint. The route is
additive: existing Iroh control messages and SQL wire/storage formats are not
changed. No migration, new runtime dependency, or default browser adapter.

### Evidence

- HTTP TDD: the new route first returned `404` in the test. The expiry check
  also failed before the route used the configured TTL cap. The final test
  covers conflicting offers, wrong role or signer, altered SDP, replay, size,
  room separation, attempt matching, expiry, and reopening a slot.
- Linux x86-64, headless Chrome for Testing `158.0.8127.18`, Playwright
  `1.65.0`, native aiortc `1.17.2`, and the Rust `chain-rendezvous` server:
  both peers opened an ordered DataChannel after exchanging their exact SDP
  via the route. The direct control selected `prflx/host`. With local coturn
  `4.6.1`, Chromium's ICE policy set to relay, and the native SDP restricted to
  relay candidates, Chromium reported the selected ICE pair as `relay/relay`.
  The test orchestrator signs and posts setup messages on behalf of both peers.
  Neither peer sends application data. This is local negotiation evidence only,
  not Chain SQL, WAN, NAT, mobile, or browser support qualification.

To reproduce the probe, install the pinned Playwright and aiortc test tools in
an isolated environment and run:

```sh
cargo build --locked -p of-chain-sdk --features native --bin chain-rendezvous
target/debug/chain-rendezvous 127.0.0.1:8080
# In another terminal:
node net/chain-sdk/tests/webrtc-signaling/run.mjs <playwright-index.mjs> <chromium-binary> <aiortc-python> http://127.0.0.1:8080/
```

For the relay-only variant, set `CHAIN_TEST_TURN` to an RTC ICE server JSON
object with `urls` (a `turn:` URL), `username`, and `credential`. The local
fixture used UDP and a loopback coturn instance that permitted loopback peer
addresses. Do not enable loopback peers on a public TURN server.

## Increment: authenticated browser/native SQL

The optional browser and native WebRTC adapters now use the public
`ChainPeer::synchronize` seam. The same signed admission binds both Endpoint
keys, Chain and application protocol, fresh nonces, and the transport binding.
The binding hashes the installed offer/answer DTLS certificate fingerprints
and ICE credentials in offerer/answerer order. WebRTC verifies the certificate
fingerprints. The adapters do not use the room ID or trust signing assertions
from rendezvous. The existing Chain ACL and store attachment checks gate
canonical SQL exchange. No SQL or persisted-data format changed. WebRTC adds
its own framing and finish messages and is not enabled by default.

### Evidence

- The public adapter test first failed because the feature did not exist. It
  now checks 1 MiB frame round-trip and invalid length/fragment rejection. A
  changed SDP fingerprint denies both mutually approved Peers at the public
  Chain SQL seam. The existing SQL suite also checks replay and session gating.
- The first external SQL restore failed after successful admission and store
  attachment: the native Peer closed before Chromium received the last queued
  SQL frame. The adapters now exchange finish markers inside the Chain deadline
  and hold the per-store gate until finish.
- Linux x86-64 Chromium `158.0.8127.18`, Playwright `1.65.0`, Rust `webrtc`
  `0.14.0`, and local coturn `4.6.1`: the same test passed direct and with both
  ICE stacks set to relay-only and both SDPs required to list relay candidates.
  One-sided approval failed and the native database acquired no test table.
  Mutual approval restored the database, including an exact 96 KiB SQL value,
  to native redb. A browser page reload and native process restart reused the
  caller-supplied keys and reapplied independent approvals. Offline insertion
  on both sides and browser deletion converged in IndexedDB and redb. Each run
  stopped rendezvous after SDP exchange and before invoking browser sync.

```sh
wasm-pack build db/wasm --target web --dev --out-dir ../../.tmp/webrtc-wasm -- --locked --features chain-webrtc
cargo build --locked -p of-chain-sdk --features native --bin chain-rendezvous
cargo test --locked -p of-chain-sdk --features native,webrtc-native --test webrtc --no-run
node net/chain-sdk/tests/webrtc-sql/run.mjs <playwright-index.mjs> <chromium-binary> .tmp/webrtc-wasm <webrtc-test-executable> target/debug/chain-rendezvous
```

Use the executable path printed by Cargo. For TURN, supply `CHAIN_TEST_TURN`
as in the signaling probe. See the latest increment below for both offerer roles.

## Increment: browser trust and both live roles

The opt-in browser handle owns its local identity and up to 256 active
approvals. It seals both with a non-extractable AES-GCM key in origin-local
IndexedDB and holds a Web Lock to prevent a stale second owner. Reopening a
missing, unreadable, or wrong-scope record does not create a new identity.
Stored state is new to the browser adapter; no SQL, native ChainTrust, or
signaling wire formats changed. The ephemeral constructor is still available
for callers who own their keys. This storage does not defend against
same-origin code, browser profile rollback, eviction, or site-data deletion.

The browser now publishes and reads SDP hints via the same-origin rendezvous
router with bounded response reads and a deadline. The browser signs the domain-separated transcript that the router verifies; the browser keeps its seed local.
The external SQL fixture uses an owned browser identity and restores approval
from storage instead of replaying browser approvals after reload.

Using the versions above, Chromium/native SQL passed direct and local UDP
TURN-only with either Endpoint offering. The suite verifies a 96 KiB value,
offline insertion and deletion, and native process and browser page restart.
Live one-sided approval and fingerprint substitution left an empty native
store without a test table. The revocation scenario waits for the first
post-admission store attachment, then commits browser revocation and verifies
that neither side completes sync and native SQL has no new table. The
rendezvous-loss scenario stops the rendezvous process at the same admitted
boundary and lets attachment and SQL finish. The browser test delays delivery
of the attachment solely to make these conditions deterministic. Separate
browser checks verify exclusive ownership, failed reopen of a missing or
wrong-scope record, duplicate creation denial, restored identity, and durable
revocation. Run the same command above with `CHAIN_TEST_NATIVE_OFFERS=1` to
exercise the reverse role. The extended relay-only suite can take more than
75 seconds; use a deadline of at least 140 seconds for each external run.

## Increment: native rendezvous orchestration and SQL session exclusion

`ChainPeer::synchronize_webrtc_sql` and the forwarding API on
`NativeChainTrust` negotiate through `RendezvousClient` without requiring an
Iroh listener. The lower key publishes an offer and waits for an answer to
that exact attempt. The higher key waits for an unanswered offer. Local approval
is required before polling and publication; revocation cancels pending work.
Canonical admission and SQL exchange run on the negotiated channel without
rendezvous. HTTP bodies and time are bounded. The application still chooses
when to start, the ICE configuration and the exact registered store. It can
retry after a conflicting hint expires; a completed or canceled attempt does
not clear the rendezvous slot early.

The public native/native test uses real HTTP and WebRTC. A second local call
with an independent HTTP client returns `Busy` while the first waits for its
answer. The service rejects a conflicting offer without replacing the first.
Both native peers then complete canonical SQL sync. A separate public test
revokes the retained approval while the responder polls; the old attempt
cancels and a new approval can start fresh polling. A second round uses
simultaneous calls and reconnects after the old hint expires. The public SQL
transport test first timed out when two different approved peers started work
against one store. The store gate now keys by the store UUID, not the remote
Endpoint. The second exchange returns `Busy` before data exchange. No database,
ACL, or wire format changed.

## Selection at integration `0d144c52`

Select **WebRTC DataChannels** as the sole browser transport for Direct Chain.
This resolves the browser/native Chain SQL transport gate, not a product
rollout. `chain-webrtc` remains opt-in and ordinary browser builds are not
changed. The Iroh WASM candidate was rejected in issue 06 before Chain
admission; generic Iroh WASM is not a second Direct Chain transport.

### Integrated acceptance

Linux x86-64, headless Chromium `158.0.8127.18`, Playwright `1.65.0`, native
Rust WebRTC `0.14.0`, and local coturn `4.6.1` over UDP. The browser uses
`WebRtcChainPeer.publish_signal` and `lookup_signal` on its origin. The native
process uses `ChainPeer::synchronize_webrtc_sql` and `RendezvousClient`; the
fixture does not sign or pass SDP on its behalf.

| Offerer  | Direct ICE                                | Relay-only ICE                                |
| -------- | ----------------------------------------- | --------------------------------------------- |
| Chromium | Pass (host and peer-reflexive candidates) | Pass (`relay/relay` at all three attachments) |
| Native   | Pass (host and peer-reflexive candidates) | Pass (`relay/relay` at all three attachments) |

Each run covers three separate admitted attempts:

1. At store attachment, before history apply, commit browser ACL revocation.
   Both exchange calls fail and the empty native store acquires no test table.
2. After reapproval, start an overlapping native call while the first holds
   its admitted session. The duplicate returns `Busy`. Stop rendezvous at the
   same boundary, then complete restore and verify the exact 96 KiB value.
3. Close the Chromium process and reopen the same profile. Restart the native
   process against the same redb file. The browser restores its identity and
   ACL without new approval. The fixture supplies the same native seed and
   explicitly re-registers the trusted store and approval. Offline inserts on
   both sides and a browser deletion converge. Separate native trust tests
   cover persisted native ACL reopen.

The live suite is the runner in the preceding reproduction command, now
using native orchestration. Set `CHAIN_TEST_NATIVE_OFFERS=0` or `1`; set
`CHAIN_TEST_TURN` for the relay run. Both sides require relay candidates and the
browser checks the selected local and remote ICE candidate types, rather than
inferring relay from the configuration. The fixture pauses the incoming store
attachment to make revocation, duplicate-call rejection, and rendezvous loss
deterministic.

### Defensive checks and limits

The integrated `native`, `sql`, and `webrtc` suites passed (30 tests, 9 ignored
fixtures or environment-qualified tests). Controlled tests cover wrong Chain,
wrong approved scope, one-sided denial, transport binding mismatch, old signed
proof rejection, incorrect rendezvous signer and expired or reused challenges.
These establish identity and freshness without claiming a live relay attack
exercise. The live suite covers cancellation before history apply, not undo of
an issued atomic commit. Cross-peer store exclusion was checked at the public
SQL seam with controlled transport, not with three live WebRTC peers.

Issue 11 qualifies browser KV direct and local TURN with SDP exchanged out of
band. Issue 12 qualifies local Chromium filesystem pulls with direct SDP, not
rendezvous or TURN. Neither result expands this SQL matrix. No WAN, NAT,
mobile, other browser engine, or Password Manager acceptance is claimed here.

## Comments

The selected browser path remains opt-in WebRTC after integration `baf9f0cf`.
The direct and local UDP TURN matrix above is the trusted SQL browser/native
run, not Password Manager TURN acceptance. Generic Iroh WASM and its rejection
fixture are not a second production Chain path.
