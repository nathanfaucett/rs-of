# Password Manager on web, extension, desktop, Android, and iOS

Status: ready-for-agent

Milestone: [Additional resource and client support](../../docs/goal.md#m4--additional-resource-and-client-support). Ticket 01 adds a product milestone for this work.

## Decision

Password Manager changes from a small reference app to a product. The target is daily use in place of Bitwarden for a person, a family, or a small group.

This reverses current guidance. `docs/goal.md`, `apps/AGENTS.md`, and `apps/password-manager/bitwarden-scope.md` now exclude native apps, mobile apps, OS autofill, TOTP, and reports. Ticket 01 changes those documents first. Until a ticket is complete and qualified, `README.md` must not claim its result.

## Problem Statement

A User can keep an encrypted vault in a browser or in the Chromium extension. The User cannot use it where most sign-ins occur: phone apps, phone browsers, and desktop apps. These gaps block the goal:

- There is no native app. OS autofill runs without a webview, so the vault cannot live only in webview IndexedDB.
- Vault encryption, item schemas, and URL matching exist only in TypeScript.
- Native SQL sync needs Linux `O_TMPFILE` (`db/sql-history/src/file_stage.rs`, `db/btree-redb/src/resource.rs`). It returns `Unsupported` on Android, iOS, macOS, and Windows.
- Direct sync binds one vault per browser profile to a Room. It opens `RTCPeerConnection` with no ICE servers, so devices on different networks usually cannot connect.
- A profile and an account can have different master passwords.
- Sharing needs a Sync Server and the web app. Revocation does not change the vault key.
- TOTP values and passkeys are stored but cannot be used.
- Loss of all devices is loss of all data unless the User exported a file.

## Goals

1. **Offline first.** Each client does all local work with no account and no network.
2. **Peer to peer.** A User's devices sync all vaults directly, on one network or across networks. A Sync Server is optional.
3. **Share vaults.** A User shares a vault with a person, with or without a Sync Server.
4. **One password.** One master password opens every vault of the User on every device. Biometrics can replace typing on a device.
5. **Fast.** The app meets the budgets below.
6. **Everywhere.** Web, browser extension, Linux, macOS, Windows, Android, and iOS.

"One password" means one master password for every vault and device. It does not mean interoperability with the 1Password product.

## User Stories

1. As a User, I want to install the app on my phone, scan a code on my laptop, and see all my vaults.
2. As a User, I want my phone to fill a username, password, TOTP code, or passkey in apps and browsers.
3. As a User, I want an edit made offline to reach my other devices without my action.
4. As a User, I want to unlock with a fingerprint or face, and use my master password after restart or biometric change.
5. As a User, I want to share a family vault and later remove a person from it.
6. As a User, I want to recover my vaults if I lose every device.
7. As a User, I want to move from Bitwarden, a browser, or another password manager without data loss.
8. As a User, I want the extension to use the unlocked desktop app, so that I unlock once.
9. As a privacy-conscious User, I want no server to learn my secrets, item names, vault names, or visited sites.

## Implementation Decisions

### 1. One vault core

- Add a Rust crate, `vault-core`. It owns the vault format, key derivation, encryption, item schemas, URL and app matching, the generator, TOTP, and passkey signing. It does no I/O and reads no clock. Callers supply rows, time, and randomness.
- Web and extension use the same crate through WASM. Delete the replaced TypeScript. Do not keep two implementations.
- WASM keys are in WASM memory. They are not nonextractable `CryptoKey` values. The decrypted items are already in the same memory boundary, so accept this trade-off, erase keys on lock, and record it in the threat model.

### 2. New vault format

The project is prerelease, so the format can change again until the first release. Each change replaces the old format directly. Do not add a migration, a version negotiation, or a reader for an old format. Users of development builds move data with an encrypted export. The format freezes at the first release in ticket 26.

| Part           | Current                                    | Target                                                            |
| -------------- | ------------------------------------------ | ----------------------------------------------------------------- |
| Password KDF   | PBKDF2-SHA-512, 600,000 iterations         | Argon2id, 48 MiB, 3 passes, 1 lane; parameters stored and bounded |
| Identity key   | RSA-OAEP 2048                              | X25519 for key wrapping, Ed25519 for signatures                   |
| Key wrapping   | RSA-OAEP with a context prefix             | HPKE (RFC 9180) with context as associated data                   |
| Item rows      | AES-256-GCM, no associated data            | AES-256-GCM, bound to vault, table, row ID, and key epoch         |
| Vault name     | Plaintext                                  | Encrypted                                                         |
| Vault key      | One key for the life of the vault          | Key epochs, so revocation can rotate the key                      |

The iOS AutoFill extension has a memory limit that vendors report as about 120 MB. This limits Argon2id memory. Measure before the format freezes.

### 3. Tauri host with native storage

- Follow `apps/management`: SvelteKit frontend, `src-tauri` beside it, a separate Cargo build, and a thin `lib.rs`. Reuse its deep-link, opener, log, and single-instance setup.
- `apps/management` is a desktop pattern only. It has mobile entry points, but its host needs Unix and desktop features, no mobile project is generated, and CI does not build it. Mobile work starts here.
- Password Manager does not embed the IdP, Management, Device, or Storage services.
- The native vault store is Rust: `vault-core` plus `ofdb-sql` on Redb. The webview keeps no vault database.
- The UI already selects a vault transport (`localVaultTransport` or `workerVaultTransport`). Add one Tauri IPC transport at that seam. UI code must not branch per platform beyond capability checks.
- IPC returns item summaries for lists and one decrypted item on demand. Set a strict CSP and minimal capabilities.

### 4. Autofill on mobile

- **Android:** `AutofillService` for forms and `CredentialProviderService` (Android 14 and later) for passwords and passkeys. The services run in the app package and call the Rust store without a webview.
- **iOS:** a Credential Provider Extension in a separate process. iOS can stop an app that holds a file lock in a shared container while suspended. Therefore the app keeps its database in its private container. It publishes an encrypted read-only snapshot to the App Group by atomic file replacement. The extension writes new credentials to an encrypted outbox. The app merges the outbox. The two processes share no database lock.
- Generated mobile projects can lose manual edits. Keep Kotlin, Swift, manifests, and entitlements in tracked plugin or template sources, and make `tauri android init` and `tauri ios init` reproducible.

### 5. One sync protocol per path

- **Direct:** native clients implement the existing Room signaling, signed approval, and frame protocol over WebRTC data channels in Rust. This gives native, web, and extension one wire protocol, does not depend on the webview, and works on Linux, where WebKitGTK WebRTC is not reliably available.
- Do not use Iroh for this path. Browsers reach Iroh peers only through a relay, so it would add a second direct protocol. `ofnet` continues to serve Nodes.
- **Storage:** native clients use the existing signed-in Storage WebSocket. A client is not an Installation Device and does not need Selection.
- `ofdb-sql` owns reconciliation on both paths. This work uses the protocol from the SQL sync redesign (`.scratch/sql-sync`).
- Signaling and TURN operators can see connection metadata. They cannot see vault data.

### 6. Identity, sharing, and revocation

- One User identity key pair opens every vault key. The master password protects the identity. Pairing one's own device transfers the encrypted identity and the vault list.
- "My device" and "another person" are different trust decisions. A person gets access to named vaults only. A person never receives the owner's identity.
- Revocation rotates the vault key to a new epoch and wraps it for the remaining members. Revocation cannot remove data that the member already has. The UI must state this and recommend new passwords.
- Read-only enforcement needs a Storage grant. Direct sharing gives read and write access, and the UI must state this.

### 7. Security rules

- Write a threat model before native code ships. Cover a stolen locked device, a malicious sync peer, a malicious server, a malicious page or app, and a compromised webview.
- Fill only after a verified match of origin, or of Android package plus signing certificate. Never submit automatically.
- Do not log secrets, item names, or URLs. Send no telemetry.
- Network calls other than sync are off by default and explained in the UI.
- An independent review must pass before a public production claim.

## Performance budgets

Fixture: 5,000 items in 3 vaults. Reference devices are recorded in ticket 25. These are initial targets. Change one only with measured evidence.

| Operation                                   | Target (p95)        |
| ------------------------------------------- | ------------------- |
| Cold start to unlock screen, desktop        | 1.0 s               |
| Cold start to unlock screen, mobile         | 1.5 s               |
| Biometric unlock to usable list             | 500 ms              |
| Master password unlock to usable list       | 1.5 s               |
| Search keystroke to updated list            | 50 ms               |
| OS autofill request to suggestions, unlocked | 300 ms              |
| One edit to a connected peer                | 2 s                 |
| iOS AutoFill extension peak memory          | 80 MB               |

## Bitwarden comparison

| Capability                                     | Now                                  | Tickets        |
| ---------------------------------------------- | ------------------------------------ | -------------- |
| Logins, notes, cards, identities, SSH keys     | Yes                                  | —              |
| Bitwarden import and export                    | Yes                                  | —              |
| Desktop apps                                   | No                                   | 05, 06, 26     |
| Android and iOS apps with autofill             | No                                   | 11, 12, 13, 14 |
| Biometric unlock                               | No                                   | 06             |
| TOTP                                           | Stored only                          | 15             |
| Passkeys                                       | Stored only                          | 16             |
| Extension: frames, multi-step, card, identity  | Top-level login forms                | 17             |
| Extension: Firefox, Edge, Safari               | Chromium, unpacked                   | 18             |
| Extension unlock through desktop               | No                                   | 19             |
| Sharing                                        | Web, with a Sync Server              | 20, 21         |
| Password health and breach check               | No                                   | 22             |
| Attachments                                    | No                                   | 23             |
| Recovery and backup                            | Manual export                        | 24             |
| Passphrases, reprompt, archive, other importers | No                                   | 03             |
| Account-free peer-to-peer sync                 | One vault, same network (Bitwarden has none) | 08, 09, 10 |

## Out of Scope

- Organizations, groups, collections, SSO, SCIM, event logs, and per-item permissions.
- Bitwarden server or client protocol compatibility.
- Public secret links (Bitwarden Send), emergency access by a third party, a CLI, and an SSH agent. Review these after ticket 27.
- Hosted signaling or TURN operated for users. The User or a distributor supplies these.
- Remote erasure and immediate global revocation.
- Watch, TV, and ChromeOS-specific apps.

## Testing Decisions

- `vault-core` has fixed test vectors. Native, WASM, Android, and iOS builds must pass the same vectors.
- Acceptance uses real clients. A mocked bridge or a unit test does not qualify a platform.
- Autofill tests use sample apps and pages on an emulator, a simulator, and one physical device per OS.
- Sync tests pair two different client types: native with web, native with extension, and native with native.
- CI builds and tests each named platform. A platform is not supported until its named workflow passes.

## Delivery order

Each phase ends with a usable product.

| Phase                       | Tickets        | Result                                                       |
| --------------------------- | -------------- | ------------------------------------------------------------ |
| A. Foundation               | 01–04          | One vault core, new format, SQL sync on each OS            |
| B. Desktop and sync         | 05–10          | Desktop app that syncs all vaults with web and extension     |
| C. Mobile                   | 11–14          | Android and iOS apps with OS autofill                        |
| D. Bitwarden-class features | 15–19, 22, 23  | TOTP, passkeys, better extension, health, attachments        |
| E. Share and recover        | 20, 21, 24     | Share without a server, revoke, and recover                  |
| F. Release                  | 25–27          | Budgets met, signed builds, independent review               |

Tickets 24, 25, and 27 can start before their phase. Start the Apple and Google account work in ticket 26 early, because device tests need it.

## Tickets

1. [Change the product scope and write the threat model](issues/01-product-scope-and-threat-model.md)
2. [Build `vault-core` and the vault format](issues/02-vault-core-and-vault-format.md)
3. [Move web and extension to `vault-core`](issues/03-web-and-extension-cutover.md)
4. [Run native SQL sync on every client OS](issues/04-cross-platform-sql-staging.md)
5. [Ship a Tauri desktop app with a native vault store](issues/05-desktop-app-and-native-store.md)
6. [Unlock with biometrics and protect the desktop session](issues/06-device-unlock-and-session-protection.md)
7. [Sync a native client through Storage](issues/07-native-storage-sync.md)
8. [Sync a native client directly with peers](issues/08-native-direct-sync.md)
9. [Sync every vault with one master password](issues/09-all-vaults-one-password.md)
10. [Connect devices across networks](issues/10-direct-sync-across-networks.md)
11. [Ship the Android app](issues/11-android-app.md)
12. [Fill and save on Android](issues/12-android-autofill.md)
13. [Ship the iOS app](issues/13-ios-app.md)
14. [Fill and save on iOS](issues/14-ios-autofill.md)
15. [Generate and fill TOTP codes](issues/15-totp.md)
16. [Create and use passkeys](issues/16-passkeys.md)
17. [Fill more forms in the extension](issues/17-extension-fill-coverage.md)
18. [Support Firefox, Edge, and Safari](issues/18-extension-browsers.md)
19. [Unlock the extension through the desktop app](issues/19-extension-desktop-link.md)
20. [Share a vault without a server](issues/20-account-free-sharing.md)
21. [Manage shares on every client and rotate keys on revoke](issues/21-share-management-and-key-rotation.md)
22. [Report weak, reused, and exposed passwords](issues/22-password-health.md)
23. [Store encrypted attachments](issues/23-attachments.md)
24. [Back up and recover without a server](issues/24-backup-and-recovery.md)
25. [Measure and enforce the performance budgets](issues/25-performance-budgets.md)
26. [Sign, publish, and update each app](issues/26-signed-releases.md)
27. [Complete an independent security review](issues/27-security-review.md)

## Risks and open decisions

- **SQL sync redesign.** Its wire protocol changes. Tickets 07 and 08 must start on the new protocol.
- **Shared app experience.** `.scratch/shared-app-experience` improves the current UI and keeps the current formats and the one-vault Room binding. That work can land first. Tickets 02, 03, and 09 then replace the format and the binding. Keep its status and recovery UI.
- **Rust WebRTC.** No library is selected. Ticket 08 tests browser interoperation and mobile builds first. If no library passes, stop and return to this spec.
- **iOS extension memory.** If Argon2id at 48 MiB does not fit, lower the memory cost before the format freezes.
- **Accounts.** The bundle ID is `com.aicacia.passwordmanager`. The maintainer must still supply the Apple and Google developer accounts.

## References

- [Android credential providers](https://developer.android.com/identity/sign-in/credential-provider) and [Chrome third-party autofill](https://android-developers.googleblog.com/2024/10/chrome-3p-autofill-services.html)
- [Apple `ASCredentialProviderViewController`](https://developer.apple.com/documentation/authenticationservices/ascredentialproviderviewcontroller) and [one-time codes](https://developer.apple.com/documentation/authenticationservices/providing-one-time-passcodes-to-autofill)
- [Suspended iOS apps and file locks](https://developer.apple.com/forums/thread/655225) and [AutoFill memory limits](https://keepassium.com/articles/autofill-memory-limits/)
- [WebKitGTK WebRTC status](https://bugs.webkit.org/show_bug.cgi?id=274711)
- [Chrome native messaging](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging)
- [Tauri distribution](https://v2.tauri.app/distribute/)
