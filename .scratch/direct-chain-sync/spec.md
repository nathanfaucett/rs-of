# Direct Chain synchronization

Status: ready-for-agent

Work status: in progress

## Integration status

All implementation topic branches are merged into `direct-chain-sync`. WebRTC is the only selected browser transport and remains opt-in. This work does not qualify Installation M3.

Qualification remains open:

- [04](issues/04-native-iroh-chaintrust.md): native revocation on an admitted connection at send, receive, and pre-apply.
- [09](issues/09-native-chain-kv-sync.md): native KV attachment rejection, active-session revocation, resource bounds, and close before retry.
- [14](issues/14-chain-security-and-qualification.md): end-to-end log and public-error checks, remaining final validation, and obsolete-code review.

## Problem Statement

A Password Manager User can create and use an encrypted vault without an account, but browser synchronization currently requires an IdP, an OAuth Client, and a Storage WebSocket. Native peer replication exists, but its Storage adapter requires Installation Device approval, Management policy, Storage Selection, and local service composition. Neither path gives two ordinary application clients a small, account-free way to synchronize directly.

Application developers need a reusable local-first library for SQL, KV, and filesystem data. Each client has its own Endpoint key pair and an independent, locally stored ACL. A shared Chain UUID identifies the application data namespace and rendezvous room. Two peers may exchange data only when each peer's local ACL contains the other peer's active public key. The default trust state remains on the User's client; an optional Service Node may retain a protected backup without becoming the runtime authorization authority.

Browser peers also need rendezvous and, where required, WebRTC signaling. That infrastructure may provide presence hints and connection setup, but it must not receive private keys, vault secrets, authorization authority, or application history.

## Solution

Build a Direct Chain synchronization SDK that composes the existing SQL, KV, filesystem, and networking interfaces. The SDK owns Chain identity, independent local ACLs, pairing, mutual peer admission, rendezvous, transport selection, per-peer synchronization scheduling, and local revocation fences. The existing persistence owners continue to own history validation, CRDT reconciliation, staging, and atomic publication.

The first product consumer is Password Manager. Two Password Manager clients can pair without User accounts and synchronize only encrypted Password Manager vault history through an application-specific protocol. Direct synchronization works while signed out and while vaults are locked. Existing OIDC/Storage synchronization remains an explicitly configured option, not an automatic fallback.

Native peers use the existing Iroh networking module. The browser transport is selected through a qualification gate: first test the existing Iroh WASM path, and use a WebRTC DataChannel adapter if that path does not meet the browser-native requirements. Ship one qualified default browser transport rather than two parallel production implementations. A small rendezvous service supplies Chain-room registration, presence hints, and any transport-specific signaling. TURN or Iroh relays remain valid when a direct network path cannot be established.

Each client persists its own ChainTrust state. ACLs are independent and are not synchronized as shared membership data. An optional Service Node backup contains the client's own trust state, excludes private keys, and is never consulted for direct admission. Restoring a Chain UUID and ACL onto a client with a new Endpoint key still requires every desired peer to approve that new key.

## User Stories

1. As a Password Manager User, I want to create and use a vault without an account, so that local use never depends on a server.
2. As a Password Manager User, I want to pair two clients directly, so that I can synchronize without OIDC sign-in.
3. As a Password Manager User, I want a shared Chain UUID in the pairing invitation, so that both clients identify the same data namespace.
4. As a Password Manager User, I want each client to generate its own Endpoint key pair, so that compromise or revocation of one client does not require sharing another client's identity.
5. As a Password Manager User, I want my private key to remain on my client, so that pairing and backup never disclose it.
6. As a Password Manager User, I want to approve the other client's public key explicitly, so that signaling cannot enroll a client for me.
7. As a Password Manager User, I want the other client to approve my public key independently, so that two-way synchronization requires mutual consent.
8. As a Password Manager User, I want one-sided ACL approval to fail closed, so that no vault metadata or history moves before mutual admission.
9. As a Password Manager User, I want my ACL available offline, so that authorization never requires a live service call.
10. As a Password Manager User, I want independent ACLs on my clients, so that each client controls its own direct peer relationships.
11. As a Password Manager User, I want either client to be able to revoke the relationship, so that either side can stop later synchronization.
12. As a Password Manager User, I want revocation to close later work on an existing connection, so that an admitted connection does not bypass learned denial.
13. As a Password Manager User, I want revocation to retain data already received, so that local history is not remotely erased.
14. As a Password Manager User, I want a changed Endpoint key to require new peer approval, so that restored ACL data cannot authorize a new identity silently.
15. As a Password Manager User, I want an authorized peer to introduce a vault missing on my client, so that my first restore needs no central Resource catalog.
16. As a Password Manager User, I want independently created vault histories to merge through the existing validated SQL workflow, so that direct synchronization does not bypass vault-format protections.
17. As a Password Manager User, I want offline edits on both clients to converge after reconnection, so that neither client is a permanent primary.
18. As a Password Manager User, I want failed sessions to reconcile again with a fresh transport, so that earlier connectivity failures do not lose committed local work.
19. As a Password Manager User, I want ciphertext synchronization to continue while my vault is locked, so that synchronization does not require retention of my master password or decrypted records.
20. As a Password Manager User, I want my master password and plaintext vault values never to enter signaling or synchronization protocols, so that the transport handles only encrypted vault history.
21. As a Password Manager User, I want direct sync status to distinguish local-only, waiting for mutual approval, connecting, syncing, synced, and stopped states, so that I can understand the actual state without interpreting network details.
22. As a Password Manager User, I want stale presence information not to block a connection attempt, so that an available peer can still synchronize.
23. As a Password Manager User, I want an established session to continue when signaling becomes unavailable, so that the rendezvous service is not a runtime data dependency.
24. As a Password Manager User, I want relayed connectivity when a direct network path fails, so that NAT does not make synchronization impossible.
25. As a Password Manager User, I want clear qualification for the browser and relay path in use, so that peer-to-peer does not falsely imply guaranteed direct UDP or broad browser support.
26. As a Password Manager User, I want an optional protected backup of my ChainTrust state on my Service Node, so that I can recover my local configuration without making the Node an authorization authority.
27. As a Password Manager User, I want private keys excluded from Service Node backup, so that backup access does not automatically permit identity impersonation.
28. As a Password Manager User, I want an ACL backup restored only as my own local state, so that backups from different clients are not merged into a global membership policy.
29. As an Application developer, I want one Chain SDK interface for peer and data synchronization lifecycle, so that my application does not reimplement rendezvous, admission, roles, retries, and revocation fences.
30. As an Application developer, I want to register SQL databases for direct history exchange, so that I can reuse the canonical SQL CRDT protocol.
31. As an Application developer, I want to register KV databases for direct history exchange, so that offline KV values, generations, and deletions converge through the canonical KV protocol.
32. As an Application developer, I want to register filesystems for metadata and content synchronization, so that file metadata completion is not mistaken for Full content availability.
33. As an Application developer, I want application-specific protocol identifiers, so that my Chain accepts only data kinds and formats owned by my application.
34. As an Application developer, I want stable application-generated data-store identities, so that peers attach the same SQL, KV, or filesystem history without a Storage Resource catalog.
35. As an Application developer, I want exact Chain, application, kind, data-store, and protocol-version checks during attachment, so that a peer cannot substitute another namespace or wire format.
36. As an Application developer, I want an authorized peer to introduce a supported new data store, so that first synchronization works without pre-provisioning every client.
37. As an Application developer, I want deterministic initiator and responder selection, so that simultaneous starts do not create incompatible SQL/KV sessions.
38. As an Application developer, I want per-peer and per-data-store session serialization, so that simultaneous reconnects do not apply competing sessions to the same store.
39. As an Application developer, I want local commit, browser wake, focus, peer-discovery, and reconnect wakeups, so that synchronization resumes without polling a central authority.
40. As an Application developer, I want bounded frames, reassembly, and queued-byte limits, so that an untrusted peer cannot cause unbounded buffering.
41. As an Application developer, I want transport-independent data adapters, so that Iroh and WebRTC use the same canonical SQL, KV, and filesystem protocols.
42. As an Application developer, I want native Iroh transport reused, so that native work does not create another networking stack.
43. As an Application developer, I want the existing Iroh WASM path tested before adding WebRTC, so that browser transport selection follows evidence and existing code is reused where possible.
44. As an Application developer, I want a WebRTC DataChannel adapter when Iroh WASM cannot meet the requirements, so that browser-native direct synchronization still has a supported path.
45. As an Application developer, I want a small rendezvous interface separated from data transport, so that signaling does not become a synchronization or authorization protocol.
46. As an Application developer, I want signed rendezvous registration challenges, so that another party cannot register as my Endpoint public key.
47. As an Application developer, I want registration expiry and heartbeat-based presence hints, so that disappeared clients eventually stop appearing available.
48. As an Application developer, I want signed, fresh, transport-bound session authentication, so that a signaling intermediary cannot substitute a different public key or replay an old acceptance.
49. As an Application developer, I want the local ACL to drive the transport allowlist, so that only approved Endpoint keys reach application admission.
50. As an Application developer, I want the SDK to check permission at admission and later send, receive, and apply boundaries, so that local revocation affects existing work.
51. As an Application developer, I want separate Chain UUIDs for isolated peer sets, so that I can prevent indirect CRDT dissemination through a shared intermediary.
52. As an Application developer, I want the direct data model kept separate from Installation Resources and Device approval, so that adding a Chain peer never grants Installation access.
53. As a maintainer, I want Password Manager's current prohibition on a second synchronization or identity model changed explicitly, so that this architecture is not introduced as an undocumented exception.
54. As a maintainer, I want one application synchronization coordinator for direct and Storage options, so that the User does not receive competing background workflows or automatic fallback between trust domains.
55. As a maintainer, I want no migration of existing vault SQL history, so that direct synchronization reuses the same local Database and encrypted vault format.
56. As a maintainer, I want no automatic transfer between Chain data and Storage Resources, so that the two authorization domains cannot merge accidentally.
57. As a security reviewer, I want the Chain UUID treated as a non-secret namespace and room identifier, so that knowledge of the room is never sufficient for admission.
58. As a security reviewer, I want no ACL exchange during peer authentication, so that each client evaluates only its own trusted local state.
59. As a security reviewer, I want invalid application data rejected before publication, so that running the same application protocol is not treated as proof of valid input.
60. As a security reviewer, I want compromised-peer limits documented, so that an allowlisted peer is understood to have read/write access to all application data stores in that Chain.
61. As a security reviewer, I want logs and public errors to exclude private keys, signatures, vault ciphertext, plaintext, tokens, and detailed remote policy failures, so that diagnostics do not disclose sensitive material.
62. As a security reviewer, I want backup integrity and rollback behavior stated explicitly, so that encryption is not mistaken for complete membership freshness.
63. As a maintainer, I want real two-client browser acceptance without IdP, Management, Device, or Storage processes, so that the account-free claim is tested rather than inferred from interfaces.
64. As a maintainer, I want tests through existing public SQL, KV, and filesystem seams, so that implementation details and engine internals do not become a second contract.
65. As a maintainer, I want direct transport, relay, reconnect, and revocation evidence recorded separately, so that loopback tests are not presented as WAN or mobile qualification.

## Implementation Decisions

### Domain and compatibility

- Introduce **Chain** as a proposed term: an application-scoped data namespace and rendezvous room identified by a random Chain UUID. A Chain is not an Installation, a global membership authority, or proof of access.
- Introduce **ChainTrust** as a proposed term: one client's persisted Chain UUID, local Endpoint identity, and independent ACL for that Chain.
- Use **Peer** for an Endpoint running the application. A direct Peer is not necessarily an approved Installation Device, and no current Device definition is broadened silently.
- Direct SQL, KV, and filesystem data stores remain outside Installation Resource catalogs in this feature. They do not acquire a User subject, Storage Selection, or Installation Resource identity merely because a Chain exists.
- Chain UUIDs are random and difficult to enumerate. Their secrecy is not an authorization control.
- Every approved peer in a Chain may read and write all application data stores registered for that Chain. There is no per-data-store ACL in this design.
- The Password Manager reference-app contract currently prohibits a second synchronization or identity model. This feature intentionally revises that contract. One application synchronization coordinator presents local, direct, and signed-in Storage states without competing background workers or hidden fallback.
- Existing local Password Manager SQL history and encrypted vault formats are reused without migration. Existing Storage Resources remain where they are and are not copied into a Chain automatically.
- Direct wire protocols start at an explicit initial version. No legacy direct protocol, compatibility shim, or silent downgrade is added because the project is unreleased.
- The existing Installation-based Storage replication path is not rewritten or removed. The direct SDK is a separate consumer of the public persistence and networking interfaces.

### ChainTrust, identity, and pairing

- Each Peer generates a unique Endpoint key pair and persists it locally. The public key is the Endpoint identity used by the ACL; the private key never enters invitations, rendezvous, synchronization, logs, or ordinary backups.
- Browser private-key persistence uses the strongest available origin-local mechanism supported by the selected implementation. Native private-key persistence uses the existing platform key-storage approach. Raw-key browser storage limitations are documented rather than described as a secure vault.
- ChainTrust contains the Chain UUID, local Endpoint public key, a local private-key reference, and independent ACL entries containing peer public keys and active or revoked state. It contains no global membership claim.
- Pairing invitations contain the Chain UUID, application protocol, rendezvous configuration, inviter public key, expiry, and a fresh invitation nonce. They contain no private key or vault secret.
- Each Peer independently imports and approves the other public key. Trust-on-first-use from rendezvous data alone is forbidden.
- ACLs are not synchronized between Peers. There is no shared administrator role, membership log, or automatic ACL merge in this feature.
- A restored ChainTrust backup applies only to the restoring client's own local state. A new local Endpoint key requires fresh approval from every desired peer.
- Local ACL changes synchronously update the transport allowlist and invalidate affected admission plans and per-peer workers.

### Mutual admission and session authentication

- Two-way synchronization requires both local predicates to hold: the initiator's ACL actively contains the responder public key, and the responder's ACL actively contains the initiator public key.
- Network connection establishment may precede admission, but no application data-store metadata, history, or content is exchanged before both peers send authenticated acceptance.
- Each Peer evaluates only its own ACL. A remote ACL claim, certificate, rendezvous record, or acceptance payload cannot substitute for the local check.
- Admission binds the Chain UUID, application protocol, both Endpoint public keys, fresh nonces from both Peers, protocol version, and the transport transcript.
- Iroh supplies Endpoint-key authentication at its transport layer. The application hello additionally binds the Chain, application protocol, and session.
- WebRTC session authentication additionally binds the application Endpoint keys to the DTLS/SDP transcript. WebRTC encryption alone is not proof of the allowlisted application identity.
- Authentication failures return bounded generic denial results. Detailed ACL state and remote error causes remain local.
- The lower ordered Endpoint public key selects the deterministic SQL/KV initiator role. Per-peer, application, kind, and data-store session gates serialize inbound and outbound work; simultaneous initiation yields deterministically.
- Either Peer can revoke independently. Learned revocation or deactivation closes later work, including work on an existing connection. Already committed local history is retained.
- No one-way synchronization fallback is provided when mutual admission fails.

### Rendezvous, presence, and transport

- A rendezvous service registers Endpoint public keys under a Chain UUID and forwards control messages. It does not own Chain membership, Resource access, CRDT history, or private keys.
- Registration requires a signed, expiring challenge bound to the Chain UUID and Endpoint public key. Registrations expire without heartbeats.
- Presence is an optimization and hint only. Local commit, focus, wake, and explicit synchronization may attempt a connection despite stale or absent positive presence.
- Established sessions do not depend on continued rendezvous availability. Reconnection uses fresh rendezvous and transport setup when needed.
- Native transport uses the existing Iroh Server, Endpoint identity, allowlist hooks, and bidirectional streams. WAN discovery and relay configuration are explicit and qualified; the current Minimal preset is not treated as proof of Internet rendezvous.
- The browser transport has one evidence-based selection gate. First qualify the existing Iroh WASM implementation for real native-browser Chain sessions. If it cannot meet interoperability, persistence, relay, or browser requirements, implement WebRTC DataChannels as the default browser adapter.
- Only one default browser transport is shipped for this feature. The unselected experimental path is not maintained as a second production synchronization stack.
- WebRTC signaling carries SDP offers, answers, and ICE candidates when WebRTC is selected. Signaling uses glare-safe negotiation and does not carry SQL, KV, filesystem, or ACL history.
- WebRTC DataChannels provide bounded ordered frame delivery to SQL/KV adapters. The adapter handles fragmentation and reassembly where browser message limits require it, with strict total-frame and queued-byte limits.
- Filesystem transport retains separate metadata and file-session semantics. It is not forced through a database-specific frame helper.
- TURN and Iroh relays are supported fallback paths. Direct peer-to-peer describes end-to-end authenticated Peers, not a guaranteed direct physical route.
- Rendezvous and relay privacy disclosures identify visible Chain identifiers, public keys, timing, addresses, and connection metadata. No plaintext vault claim is made for metadata.

### Data-store registration and synchronization

- The Chain SDK exposes one small public lifecycle interface for creating or restoring ChainTrust, pairing, removing a peer, registering an application data store, requesting synchronization, observing status, and closing.
- Transport choice, session roles, reconnects, frame adaptation, and policy fencing stay behind that interface.
- Applications explicitly register supported data stores. Attachment validates the exact Chain UUID, application protocol, data-store kind, stable application-generated data-store ID, and protocol version.
- An authorized Peer may introduce a supported data store absent locally. The application validates the introduction before creating or publishing local persistence.
- SQL and KV use their existing caller-supplied ordered frame transports and canonical history protocols. Their engines continue to own validation, staging, atomic apply, tombstones, and reconciliation.
- Direct SQL integration preserves the existing validated replica workflow for initial restore and independent-history merge. A direct SQL peer adapter supplies real pinned snapshots, guarded outcomes, and recovery behavior required by that workflow; it must not return synthetic publication receipts or bypass application validation.
- Routine established SQL exchange may use the existing direct history session only after the store has an established validated binding, matching the current replica workflow's trust assumptions.
- KV uses bounded broad or selected history reconciliation as supported by its existing facade. No Storage WebSocket adapter is reused for KV.
- Filesystem uses its existing metadata Transport and FileSessionService interfaces. Content retrieval and Full Residency are explicit later operations; metadata completion never reports content completion.
- Local commit notifications schedule work but are not durable remote replay. Reconnect and restart perform fresh history reconciliation.
- Remote-only writes, peer discovery, browser focus, browser wake, and application explicit requests schedule reconciliation. No claim of transparent multihop forwarding or guaranteed real-time delivery is made.
- Earlier valid committed batches may survive a later failed session. Failed transports are closed and replaced rather than reused.
- Application data validation runs before local publication where the existing facade provides staged validation. Canonical history validation is not treated as application-schema, ciphertext, or semantic validation.
- Data-store and protocol limits cover frame size, inventory size, session size, content chunk size, pending sessions, and queued outbound work.

### Password Manager integration

- Password Manager registers only its versioned encrypted-vault SQL protocol. It does not expose generic SQL, KV, filesystem, or arbitrary Resource attachment endpoints.
- Direct synchronization uses the same persistent local SQL Database and existing vault history record policy and validation as the current Storage attachment.
- Only encrypted vault history crosses direct transport. Master passwords, Account Encryption Keys, decrypted private keys, plaintext records, and Endpoint private keys are never supplied to the Chain SDK or rendezvous service.
- Direct synchronization can run while signed out and while the vault is locked because it handles ciphertext only.
- An authorized Peer can introduce a missing vault and can write or delete all vault history in the Chain. The UI and security documentation state this trust explicitly.
- The existing Storage sign-in path and direct Chain path share the application's synchronization coordinator and status model. Neither path silently falls back to the other after denial or failure.
- Direct status distinguishes mutual-admission failure from transport failure without exposing the remote ACL.
- Local vault CRUD, lock/unlock, encrypted backup, and signed-in Storage behavior retain their existing public workflows unless a required shared-coordinator contract change is documented.
- The reference application remains a development reference, not a production password manager or a new cryptographic qualification claim.

### Optional Service Node backup

- Service Node backup is optional and disabled by default. Direct synchronization never requires IdP, Management, Device, or Storage availability.
- A backup contains one client's own ChainTrust state, not an aggregated Chain ACL and not private keys.
- Backups use authenticated encryption and an authenticated revision. The Service Node is not permitted to modify membership merely because it stores the backup.
- Restores do not merge backups from different clients and do not make the newest server timestamp authoritative.
- Authenticated revisions and peer comparison detect replay where possible. A Service Node can still withhold newer state; enrollment of a new Endpoint key therefore still requires approval from an existing authorized Peer.
- Service Node storage may reuse existing authenticated Storage APIs after explicit User sign-in and consent. That adapter remains separate from the direct transport and cannot become an implicit authorization dependency.

### Security and multi-peer behavior

- An allowlisted Peer is trusted for all application data stores in the Chain. Same-application protocol checks do not prove that remote code is unmodified.
- Pairwise ACLs control direct connections only. If A exchanges with B and B exchanges with C, A's CRDT history can reach C through B even when A and C deny a direct session.
- Separate Chain UUIDs are required when data must not disseminate between peer sets. No transitive non-forwarding guarantee is added to the CRDT protocols.
- Revocation is local and takes effect when learned. It does not guarantee immediate global denial, remote deletion, or erasure of previously delivered history.
- Public API errors and logs exclude secret material and sensitive payloads. Remote denials do not reveal which ACL entry or policy failed.
- Persisted direct data, trust state, wire protocols, and Service Node backup formats each receive an explicit initial compatibility decision. No automatic migration of current Installation or Password Manager state is introduced.

## Testing Decisions

- Good tests assert externally visible behavior: mutual admission, encrypted data convergence, application validation, local revocation, persistence, transport recovery, and content availability. They do not assert private worker layout, internal engine calls, or implementation-specific frame counters.
- The primary new module seam is the public Chain SDK interface. Contract tests consume real SQL, KV, and filesystem facades through that interface with controlled transports. This is the single new cross-layer test seam.
- Existing public data seams remain the canonical lower-level guards: SQL validated replica and direct history exchange, KV browser and native history exchange, and filesystem Transport plus FileSessionService. No engine-internal test-only synchronization interface is added.
- The highest product seam is the existing Password Manager browser workflow. Acceptance uses two isolated client profiles, the production application build, real IndexedDB, the real rendezvous service, and the selected real peer transport. It does not add an app-internal fake sync controller for qualification.
- Account-free acceptance runs without IdP, Management, Device, or Storage processes. A lightweight rendezvous process and any required relay are the only infrastructure.
- Prior art includes native direct SQL peer-session tests, browser SQL history synchronization tests, Password Manager initial-merge and incoming-commit refresh tests, browser KV offline-write/deletion tests, native Storage connected-peer authorization tests, and the real Linux Full filesystem synchronization scenario.
- Loopback and in-memory transports remain useful for deterministic fault coverage but do not qualify browser-native interoperability, NAT behavior, relay behavior, or WAN reconnection.
- Browser transport selection uses the same external acceptance suite for the Iroh WASM candidate and, if needed, the WebRTC candidate. Selection requires authenticated native-browser SQL convergence, restart, offline merge, relay operation, and revocation evidence.
- Password Manager acceptance verifies signed-out pairing, mutual ACL approval, one-sided denial, first vault introduction, independent offline edits and deletions, locked-client ciphertext sync, clean-profile restore, restart, and revocation without remote deletion.
- SQL tests specifically prove that direct initial restore and independent-history merge retain existing vault validation and real uncertain-publication recovery behavior. No test may accept a fabricated receipt as success.
- KV tests prove offline values, generations, deletions, restart, and repeated reconciliation through the public facade.
- Filesystem tests prove metadata convergence and then explicit content materialization. A metadata-only pass cannot satisfy Full content acceptance. Browser OPFS and native persistence receive separate evidence.
- Authorization tests cover unknown keys, one-sided ACL entries, revoked keys, wrong Chain UUIDs, wrong application protocols, wrong data-store kinds or IDs, unsupported versions, replayed nonces, and transcript substitution.
- Active-session revocation tests cover admission, send, receive, and pre-apply fences. Tests also prove that already received data remains local.
- Rendezvous tests cover signed registration, impersonation rejection, expiry, stale presence, signaling loss during an established session, reconnect, and relay-only connectivity.
- Simultaneous-start tests prove deterministic role selection and per-data-store serialization. Fault-injection tests cover interrupted frames, bounded reassembly, queue limits, canceled receives, and fresh-transport retry.
- Multi-peer tests explicitly demonstrate possible indirect dissemination through a shared Peer and verify that separate Chain UUIDs prevent that data path.
- Backup tests cover optional authenticated encryption, private-key exclusion, independent restore, replay detection where possible, withheld-update limitations, and mandatory reapproval of a new Endpoint key.
- Validation follows repository policy: focused Rust and TypeScript tests during implementation, affected feature and package checks, real browser acceptance for synchronization behavior, and native process or mount tests where filesystem claims require them.
- Chromium is the first browser qualification target. Other browsers, mobile browser engines, native mobile platforms, and broad WAN conditions receive no support claim without their own runs.

## Out of Scope

- A globally shared ACL, administrator-signed membership chain, automatic ACL synchronization, or consensus about Chain membership.
- Per-data-store permissions, read-only peers, cross-User shares, folder ACLs, and Unix-style grants.
- Automatic mapping between Chain data and Installation Resources, User subjects, Device approval, Storage Selection, or Management policy.
- Automatic migration or bridging between direct Chain history and existing Storage Resources.
- A one-way synchronization mode when mutual ACL approval is absent.
- Remote erasure, guaranteed global revocation, durable replay through rendezvous, or guaranteed real-time delivery.
- Transparent multihop transport forwarding or a promise that direct ACL denial prevents indirect CRDT dissemination.
- Guaranteed direct UDP, infrastructure-free WebRTC, or elimination of every possible relay.
- Shipping both Iroh WASM and WebRTC as parallel production browser synchronization stacks for this feature.
- A new SQL, KV, filesystem, CRDT, or encrypted-vault persistence engine.
- Generic SQL/KV/filesystem attachment in Password Manager beyond its encrypted vault protocol.
- Private-key export, ordinary private-key synchronization, or Service Node escrow.
- Production password-manager qualification, new vault cryptography, or changes to the master-password and Account Encryption Key design.
- Publication of new packages to npm or support claims for every browser, phone, desktop platform, and relay deployment.
- Completion claims for the existing Installation-based M3 workflow solely from direct Chain tests.

## Further Notes

- The current native Storage Iroh adapter demonstrates useful admission, retry, and policy-fencing behavior, but it cannot be reused unchanged without retaining Installation Device and Storage dependencies.
- The current SQL, KV, and filesystem facades already provide the required transport-neutral ownership seams. The main new work is local trust composition, rendezvous, authenticated transport, and application lifecycle.
- The current Password Manager reference-app restriction against a second synchronization or identity model is a deliberate conflict surfaced by this specification. Implementation must revise that contract and current documentation rather than adding an undocumented parallel workflow.
- This work relates to M3 offline convergence and M4 additional client and mesh support, but it is a separate direct application path. It does not complete the existing Installation-based milestone acceptance by itself.
- Domain documentation must distinguish proposed Chain and ChainTrust terms from current Installation, Device, Endpoint, Resource, Replica, and Selection definitions before stable support claims are written.
- Service Node backup is an availability feature, not a return to mandatory central authorization. Direct connectivity and local vault use must continue when that Node is absent.
