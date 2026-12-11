# Direct Peer SDK and device settings

Status: ready-for-agent

Work status: resolved

Acceptance exception: the [signed-in Storage regression](issues/03-add-password-manager-direct-sync.md#comments) is waived for this spec.

## Problem Statement

An application can use local SQL, KV, or File System data without an account. It needs a simple way to sync with approved Peers without using signed-in Storage or implementing WebRTC setup itself. Users need to see, approve, and remove their devices without giving a server that authority.

## Solution

Add a small direct peer interface to the existing application SDK: list, add, and remove locally approved public keys; watch approved Peers; open a transport to one Peer. It uses the separate [Peer Signaling Server](../peer-signaling/spec.md) to list connections and send small messages in a shared Room. Key introductions and WebRTC setup use the same send operation. The SDK starts WebRTC only after each Peer has the other's public key in its own ACL. Applications give the resulting transport to the existing SQL, KV, or File System interface. Password Manager demonstrates the workflow in **Settings → Devices** without changing signed-in Storage sync.

## User Stories

1. As an app developer, I want to list the public keys I approved, so that I can show trusted Peers even when they are offline.
2. As an app developer, I want to add and remove a key, so that local approval changes do not depend on a server.
3. As an app developer, I want to supply a local list or persistence adapter, so that I can use memory, a file, or the app's existing store.
4. As an app developer, I want duplicate adds and removals to be safe to repeat, so that a retry does not create duplicate approvals or reopen a revoked session.
5. As an app developer, I want an initial peer list and subsequent updates, so that a UI can distinguish approval from a recent discovery hint.
6. As an app developer, I want one call to open a transport to an approved key, so that I do not manage SDP, ICE, or connection retries in app code.
7. As an app developer, I want to pass that transport to existing SQL, KV, or File System interfaces, so that I do not write another sync protocol.
8. As an app developer, I want to select the local data handle and sync scope, so that joining a Room never attaches a store automatically.
9. As an app developer, I want one connection attempt to close before retry, so that failed connections and obsolete results cannot leak into new attempts.
10. As a User, I want Settings to generate a Room phrase or let me enter an existing one, so that my devices can find each other without an account.
11. As a User, I want to display my current device's public key, QR code, and share link, so that I can send its identity to another device before either device is approved.
12. As a User, I want to scan a QR code, open a share link, or paste a public key, so that I can review a device without needing a camera or an existing connection.
13. As a User, I want to compare a fingerprint and confirm the add, so that opening an invitation never grants approval by itself.
14. As a User, I want to see approved devices with a label and last-seen hint, so that I can recognize a device without relying on its online status.
15. As a User, I want to remove a device even if it is offline, so that it cannot start another session with me without fresh approval.
16. As a User, I want my device identity and approvals to survive reopening the app, so that normal restart does not require pairing again.
17. As a User, I want to request sync even if a presence hint is stale, so that I can try to reconnect without waiting for a status update.
18. As a Password Manager User, I want my locked vault to sync encrypted history and restore into a clean profile, so that I can use it from another approved device without signing in.
19. As a Password Manager User, I want offline edits to converge after reconnect, so that a temporary network loss does not lose work.
20. As a Password Manager User, I want direct sync and signed-in Storage to stay separate, so that a failure does not move my vault or silently select another sync mode.
21. As a User, I want B to request pairing in a temporary exchange Room after one scan, so that A can review B's key first and B can then review A's key.

## Implementation Decisions

### Ownership and public interface

- Direct peer composition belongs in the existing application SDK, independent of its OIDC and Storage lifecycle. `ofnet` owns generic native transport. SQL, KV, and the File System own their data and reconciliation. The application owns store selection, approval consent, local labels, validation, and when to request sync. No standalone peer SDK, store registry, or dependency from data packages back to peer discovery or identity.
- A Peer is an Endpoint identified by a public key. “Devices” is an app UI label, not Installation Device approval. A Room is a signaling address; it is not an Installation, a Storage Resource namespace, or proof of data access.
- The interface provides list/add/remove, a watch that emits the initial approved list and returns an unsubscribe function, and a cancelable open by approved key and caller-supplied sync scope. Watch entries distinguish recent presence from absent or unknown presence; they never imply authenticated connectivity. Late results from a canceled or obsolete open are closed rather than returned as current.
- Store approvals as a caller-owned local ACL. Reject invalid and local keys and make duplicate mutations idempotent. The host loads its identity outside the sync adapter. The browser supplies a signing capability backed by an origin-local protected key; native callers supply a configured Endpoint. Local private keys do not enter invitations, synced stores, logs, or signaling. Do not claim origin storage protects against compromised same-origin code.
- A successful remove immediately invalidates the local approval for open, send, receive, and pre-apply checks and cancels pending opens and active sessions for that key. Revocation does not wait for another Peer or the signaling server. If a known revocation cannot be persisted, fail closed for that Peer in the current runtime and report that removal must be retried before it is durable. Re-adding a key never revives old sessions. A commit already issued can finish; no global revocation or remote erasure is implied.

### Device settings and Room setup

- Password Manager provides a device list, removal, and **Add device** with a QR code or share link. User-assigned device labels stay local. Raw public-key paste remains a local, one-way add.
- Generate 128 bits with the platform CSPRNG and encode them as a 12-word English BIP-39 mnemonic with its checksum. Decode the words locally to the original entropy; trim whitespace, accept case differences, and validate the checksum. Do not accept an arbitrary user-chosen phrase or use the BIP-39 wallet seed or passphrase workflow. The v1 Room ID is the lowercase hex SHA-256 digest of the ASCII label `of/direct-peer-room/v1`, one zero byte, and the 16 decoded bytes. Publish shared test vectors. Never send the mnemonic or entropy to signaling, put it in a URL, or derive an Endpoint key from it. Tell Users not to reuse a vault recovery phrase.
- The SDK does not derive a data scope from Room membership. Password Manager deliberately defines one direct vault slot per Room and uses the Room ID with its versioned vault protocol to identify that slot on both clients. Bind a vault only after explicit consent, to one durable sync scope. Do not rebind it automatically on a Room change or bridge it to Storage. A clean profile can explicitly open the same slot after it joins and completes mutual approval.

### Exchange keys in a temporary Room

1. **A starts the exchange.** A generates a fresh, random 32-byte Room ID and joins that temporary Room before showing the QR code or link. The versioned HTTPS fragment carries the exchange Room ID, A's room connection ID, and A's public key. Clear the fragment after parsing. The link contains neither the sync Room phrase nor a private key. The temporary Room is separate from the application's sync Room and never identifies a store.
2. **B requests pairing.** B scans or opens the link, joins the temporary Room, and sends A an addressed JSON pairing request with B's public key. Nothing is added to B's ACL yet.
3. **A accepts or rejects.** A checks the request and displays B's fingerprint. On accept, A saves B's key to its own ACL and sends B an acknowledgment that includes A's public key. On reject, A sends a rejection and does not save B's key.
4. **B accepts or rejects.** After verifying A's acknowledgment against the key in the invitation, B displays A's fingerprint. On accept, B saves A's key to its own ACL and sends a final acknowledgment. On reject, B sends a rejection and leaves its ACL unchanged.

- Use ordinary addressed Room messages for the request, acknowledgments, and rejections. Sign them for the specific exchange Room, message type, and intended Peer. Match replies to the pending request. Signatures prove control of a key, not the User's intent; only local confirmation changes an ACL. Ignore unrelated or duplicate messages and accept only one pairing request per invitation. No new server operations or WebRTC connection are needed for the exchange.
- Leave the temporary Room on completion, rejection, cancel, or timeout. A disconnect or lost acknowledgment leaves the exchange incomplete, not automatically approved. A key already confirmed and saved stays in that device's ACL until removed. A retry uses a new QR code or link and a new temporary Room. Local data use and existing approvals do not depend on signaling availability.

### Open a WebRTC transport

- **No WebRTC until both Peers approve.** The opener checks its ACL and sends a signed connect request as an ordinary room message. The recipient verifies it, checks its own ACL, and sends a signed acceptance. Bind these messages to the Room, both keys, and a fresh, expiring attempt ID; the acceptance confirms that exact request. The server does not check them. If either ACL entry is missing, neither SDK starts WebRTC. Revocation cancels pending local work; an expired or replayed acceptance is not approval.
- After acceptance, use the browser's `RTCPeerConnection` with one reliable ordered DataChannel. Exchange one SDP offer and answer with gathered ICE through the same room send operation. One live attempt per Peer pair is enough; if both sides request at once, use public key order to choose the offerer. No temporary pairing transport, custom negotiation service, general session registry, or second protocol for handing a channel to a store.

### Connection and owner adapters

- Verify the expected Endpoint keys on the live channel with a signed proof bound to the negotiated DTLS fingerprints. Do not trust the Room roster or SDP as proof of identity. Check the app protocol, agreed store scope, kind, and version before handing the transport to an owner. The transport does not open local stores or implement history exchange.
- One connection attempt is single-use. Apply the transport's frame and queued-byte limits before buffering, including DataChannel fragmentation and reassembly as needed by the owner protocol. Close failed or denied transports and unblock pending I/O before retry. Use a new attempt for reconnect. Do not treat presence as a prerequisite for trying a known Peer. A live connection does not depend on continued service availability.
- Use existing SQL and KV ordered frame interfaces. Use the separate File System metadata and file-session interfaces; metadata completion never indicates that file bytes are local. If a browser binding does not expose an existing owner interface, expose that interface in its package. Do not route the File System through a SQL transport trait or add a common store interface. Keep native Iroh use independent of the browser adapter.
- Password Manager uses the validated SQL replica workflow for first restore, independent-history merge, and uncertain publication. A direct responder must supply real pinned snapshots, guarded publication and receipts, and resolution of uncertain writes. Reuse the existing replica interface where it fits. Any missing transport-independent operation belongs to the SQL owner, not a second SDK journal. Do not use raw history exchange as a shortcut for unbound vaults. Keep local vault use, direct sync, and signed-in Storage under one application coordinator. Preserve vault encryption, the application validator, and the existing Storage workflow. No automatic fallback, catalog bridge, or data transfer between modes.

### Compatibility

- Direct peer sync starts with a new wire protocol and local approval state. Preserve vault data and its encryption format. Do not automatically rebind or transfer an existing vault when direct sync is enabled. A deliberate handoff may use the existing export/import workflow. Preserve Installation-based sync contracts.

## Testing Decisions

- The highest seam is the production Password Manager UI with two isolated Chromium profiles and the real Peer Signaling Server. Verify that A joins a unique temporary Room before displaying its QR code, both devices join that Room, and B's request changes neither ACL. Confirm on A and verify only A's ACL changes; then confirm on B and verify B's ACL changes and the exchange ends. Cover rejection on either side, cancel, raw key paste, unrelated Rooms, expired invitations, spoofed metadata, and a lost acknowledgment. No WebRTC is opened in the exchange Room. After both approvals, verify that the devices can open a WebRTC connection in their sync Room. Then verify Room creation and join, mutual approval, local persistence over restart, removal, account-free locked-vault sync, clean-profile restore, and offline convergence. A third Endpoint in the same Room must not cause sync WebRTC setup or get history. Verify established sync during signaling loss, fresh reconnect after recovery, and continued local use when offline.
- Test the public SDK with real browser DataChannels. Test both one-sided approval directions and expired or replayed acceptance: neither browser creates a peer connection or emits SDP or ICE. Cover revocation during preflight and negotiation. Then check watch updates, stale presence, wrong key/scope/kind/version, substituted signaling, frame and queue bounds, close before retry, and revocation at send/receive/pre-apply on an admitted connection. Generic errors omit keys, proofs, SDP credentials, and payloads. Test observable outcomes, not private worker layout. An atomic commit already issued is outside the revocation guarantee.
- Use the owner interfaces for KV restart, offline deletes and repeat convergence, and File System metadata plus actual content reads. Verify browser File System pulls separately from native Full/FUSE. Only claim a native process or mount workflow if its real-owner test passes. Cover interrupted SQL publication through the validated owner interface. Keep the existing real Storage browser acceptance as a regression test.
- Prior art: Password Manager offline and Storage browser tests, SQL replica publication tests, and the owner-level KV and File System synchronization tests. Run affected Rust and TypeScript checks plus real composition tests.

## Out of Scope

- A new Rust peer SDK, new history protocols, shared membership policy, server-owned ACLs, or account/Installation administration.
- Peer approval backup, automatic migrations, direct store catalogs, automatic vault rebinding, or fallback between Storage and direct sync.
- Browser-to-native WebRTC and Iroh WASM. The initial browser path is Chromium-to-Chromium WebRTC; native Iroh is a separate transport. No new full browser File System replication, mobile, WAN, or relay qualification implied.

## Further Notes

- [Peer Signaling Server](../peer-signaling/spec.md) owns the signaling contract and service limits. A transport can be proved before the service is ready; product acceptance needs both specs.
- Direct peer sync does not complete [Installation M3](../../docs/goal.md#m3--two-device-offline-use-and-administration).
