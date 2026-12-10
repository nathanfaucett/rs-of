# 06: Qualify the Iroh WASM browser candidate

**What to build:** Prove or reject the existing Iroh WASM path as the single default browser transport by running the Chain SQL acceptance workflow between a real browser client and a native Peer.

**Blocked by:** 05 — Add Chain-room rendezvous and presence.

**Status:** ready-for-agent

**Work status:** resolved

- [ ] The browser candidate creates or restores a persistent Endpoint identity and independent Chain ACL without sending private keys to rendezvous.
- [ ] A real browser and native Peer complete mutual authenticated admission and SQL history exchange through the public Chain SDK.
- [ ] Offline edits and deletions converge, and restart preserves local identity, ACL, and SQL history.
- [ ] One-sided approval, wrong Chain identity, transcript substitution, and active-session revocation fail closed.
- [ ] Relayed browser-native connectivity and rendezvous loss during an established session have explicit results.
- [ ] Browser queued-byte, frame-size, pending-receive, and close behavior remain bounded and release pending work on failure.
- [ ] Success selects Iroh WASM as the default browser adapter and records the exact supported browser and relay configuration.
- [x] Reproducible inability to meet a required acceptance check records the failing external behavior and triggers the WebRTC fallback instead of retaining two production browser stacks.
- [x] Controlled loopback success is not reported as browser-native or WAN qualification.

## Resolution: existing candidate rejected

Integration basis: `050240fc94d31fb8ecc6019520061f57ef43fcd0` contains issue 05 at `1ddeda44aa5d450d35911690da2f4a285207ee3c`. The workspace lock selects Iroh `1.6.0` for native and WASM, not the minimum version in the manifests.

External run: Linux x86-64, headless Chrome for Testing `158.0.8127.18`, Playwright `1.65.0`, Node `26.5.0`, separate Iroh relay `1.4.1`, one relay URL, no native IP transports. Final run used `http://127.0.0.1:42731/`:

1. The existing native-only SQL discovery and recovery test passed over that relay (`1 passed`). This is a control, not browser acceptance.
2. Chromium opened `ws://127.0.0.1:42731/relay`. The existing browser WASM `WebServer.open_stream` sent `[1,4,9]` and received `[2,5,10]` from the separate native `data/1` control.
3. The same browser Endpoint, with the lower public key and explicit peer allowlisting on each side, dialed the actual native Chain SDK listener with a registered SQL store. It failed before Chain admission: `aborted by peer: the cryptographic handshake failed: error 120: peer doesn't support any known protocol`. The initial acceptance assertion failed with the same alert; the rejection probe reproduced it on two subsequent runs.

`WebServer.open_stream` offers only `data/1`; the native SQL listener requires `of-chain/direct-sql/1`. The public WASM API cannot select the SQL ALPN, accept incoming Chain streams, or supply the TLS exporter binding required by native Chain admission. A successful `data/1` stream is not a substitute for any of these checks. This rejects the existing browser candidate, not all possible adapters built on upstream Iroh. Do not select Iroh WASM as the default. The result triggers the fallback in issue 07; this issue does not implement it.

No browser Chain SQL session was established. Persistent identity/ACL, offline convergence and deletion, restart, admission negatives and revocation, rendezvous loss during a browser session, and frame/queue/close bounds remain unqualified. The relay was local; no WAN, NAT, mobile, or other browser claim. No production code, persisted format, API, or wire change.

### Reproduce

From the issue worktree root:

```sh
wasm-pack build net/iroh-chain-wasm --target web --dev --out-dir ../../.tmp/browser-candidate -- --locked
cargo test --locked -p of-chain-sdk --features native --test native --no-run
node net/chain-sdk/tests/browser-candidate/run.mjs <playwright-index.mjs> <chromium-binary> <relay-binary> <native-test-executable>
```

Use the native executable path printed by Cargo. The relay binary must print its local `http://127.0.0.1:<port>/` address on stdout and stay running. To build the one used here, place `net/chain-sdk/tests/browser-candidate/relay.rs` in `src/main.rs` in a standalone Cargo project under `.tmp/` with `iroh-relay = { version = "=1.4.1", default-features = false, features = ["server"] }` and `tokio = { version = "1.52", default-features = false, features = ["macros", "rt"] }`. Use an empty `[workspace]` table so the main workspace is not changed.

The probe exits successfully only when both controls pass and Chromium reproduces the specific ALPN rejection. Setup failures, other errors, and an unexpected stream open do not select either transport. The temporary browser seed is injected into the test page, not sent to a rendezvous service.
