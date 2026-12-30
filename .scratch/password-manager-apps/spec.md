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

The project is prerelease, so the format can change again until the first release. Each change replaces the old format directly. Do not add a migration, a version negotiation, or a reader for an old format. Users of development builds move data with an encrypted export. The format freezes at the first public release (tickets 65–68).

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

Fixture: 5,000 items in 3 vaults. Reference devices are recorded in tickets 63 and 64. These are initial targets. Change one only with measured evidence.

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
| Desktop apps | No | 10–13, 65 |
| Android and iOS apps with autofill | No | 23–34 |
| Biometric unlock | No | 14, 15, 24, 31 |
| TOTP | Stored only | 35–37 |
| Passkeys | Stored only | 38–40 |
| Extension: frames, multi-step, card, identity | Top-level login forms | 41–43 |
| Extension: Firefox, Edge, Safari | Chromium, unpacked | 44, 45 |
| Extension unlock through desktop | No | 46, 47 |
| Sharing | Web, with a Sync Server | 56–59 |
| Password health and breach check | No | 51, 52 |
| Attachments | No | 53–55 |
| Recovery and backup | Manual export | 60–62 |
| Passphrases, reprompt, archive, other importers | No | 48–50 |
| Account-free peer-to-peer sync | One vault, same network (Bitwarden has none) | 07–09, 19–22 |

## Out of Scope

- Organizations, groups, collections, SSO, SCIM, event logs, and per-item permissions.
- Bitwarden server or client protocol compatibility.
- Public secret links (Bitwarden Send), emergency access by a third party, a CLI, and an SSH agent. Review these after ticket 69.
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

Work any ticket whose blockers are complete. Phases group related results; they are not blockers. Tickets 01, 05, and 18 can start immediately.

| Phase | Tickets | Result |
| --- | --- | --- |
| A. Foundation | 01–09 | One vault core, the new format, and all vaults synced with one master password in browsers |
| B. Desktop and sync | 10–22 | Desktop app that syncs with web and extension |
| C. Mobile | 23–34 | Android and iOS apps with OS autofill |
| D. Features | 35–55 | TOTP, passkeys, better extension, health, and attachments |
| E. Share and recover | 56–62 | Share without a server, revoke, and recover |
| F. Release | 63–69 | Budgets met, signed builds, and an independent review |

Pairing for many vaults ships on web first (07 and 08). Native pairing then implements only that model. Start the Apple and Google account work early, because physical device tests need it.

## Tickets

### A. Foundation

- [01. Change the product scope and write the threat model](issues/01-product-scope-and-threat-model.md)
- [02. Match sites and generate passwords in Rust](issues/02-match-and-generate-in-rust.md)
- [03. Unlock and share with the new identity keys](issues/03-identity-keys.md)
- [04. Protect items and vault names in the new format](issues/04-item-rows.md)
- [05. Sync native Replicas on macOS and Windows](issues/05-staging-macos-windows.md)
- [06. Sync native Replicas on Android and iOS](issues/06-staging-mobile.md)
- [07. Sync all vaults with one pairing](issues/07-sync-all-vaults.md)
- [08. Move the identity to a new device](issues/08-move-identity.md)
- [09. Change the master password on all devices](issues/09-password-change-sync.md)

### B. Desktop and sync

- [10. Keep a local vault in the desktop app](issues/10-desktop-local-vault.md)
- [11. Do daily item work on desktop](issues/11-desktop-item-work.md)
- [12. Run the app on macOS and Windows](issues/12-desktop-macos-windows.md)
- [13. Lock the desktop session and clear the clipboard](issues/13-desktop-session-protection.md)
- [14. Unlock with Touch ID and Windows Hello](issues/14-biometric-desktop.md)
- [15. Unlock through the Linux system prompt](issues/15-linux-device-unlock.md)
- [16. Sign in from desktop](issues/16-desktop-sign-in.md)
- [17. Sync desktop through Storage](issues/17-desktop-storage-sync.md)
- [18. Prototype Rust WebRTC](issues/18-rust-webrtc-prototype.md)
- [19. Pair desktop with a browser](issues/19-desktop-pairing.md)
- [20. Sync desktop directly](issues/20-desktop-direct-sync.md)
- [21. Connect across networks](issues/21-connect-across-networks.md)
- [22. Get relay settings from a Node](issues/22-node-relay-settings.md)

### C. Mobile

- [23. Keep a local vault on Android](issues/23-android-local-vault.md)
- [24. Unlock and protect the Android app](issues/24-android-session.md)
- [25. Pair and sync Android](issues/25-android-sync.md)
- [26. Fill logins in Android apps](issues/26-android-fill-apps.md)
- [27. Fill logins in Android browsers](issues/27-android-fill-browsers.md)
- [28. Save logins and fill cards on Android](issues/28-android-save-and-other-fill.md)
- [29. Offer passwords in Credential Manager](issues/29-android-credential-manager.md)
- [30. Keep a local vault on iOS](issues/30-ios-local-vault.md)
- [31. Unlock and protect the iOS app](issues/31-ios-session.md)
- [32. Pair and sync iOS](issues/32-ios-sync.md)
- [33. Fill logins on iOS](issues/33-ios-fill.md)
- [34. Save logins on iOS](issues/34-ios-save.md)

### D. Features

- [35. Show and copy TOTP codes](issues/35-totp-view.md)
- [36. Scan and fill TOTP codes in the extension](issues/36-totp-extension.md)
- [37. Fill TOTP codes on mobile](issues/37-totp-mobile.md)
- [38. Create and use passkeys in the extension](issues/38-passkeys-extension.md)
- [39. Use passkeys on Android](issues/39-passkeys-android.md)
- [40. Use passkeys on iOS](issues/40-passkeys-ios.md)
- [41. Fill multi-step and dynamic forms](issues/41-extension-dynamic-forms.md)
- [42. Fill frames and block clickjacking](issues/42-extension-frames.md)
- [43. Fill cards and identities in the extension](issues/43-extension-cards.md)
- [44. Support Firefox and Edge](issues/44-extension-firefox-edge.md)
- [45. Support Safari](issues/45-extension-safari.md)
- [46. Link Chrome to the desktop app](issues/46-desktop-link-chrome.md)
- [47. Link other browsers on each desktop OS](issues/47-desktop-link-all.md)
- [48. Generate passphrases and usernames](issues/48-generator-modes.md)
- [49. Reprompt and archive](issues/49-reprompt-archive.md)
- [50. Import from browsers and 1Password](issues/50-importers.md)
- [51. Report weak and reused passwords](issues/51-password-health.md)
- [52. Check for exposed passwords](issues/52-breach-check.md)
- [53. Attach files and sync through Storage](issues/53-attachments-storage.md)
- [54. Sync attachments directly](issues/54-attachments-direct.md)
- [55. Use attachments in native apps](issues/55-attachments-native.md)

### E. Share and recover

- [56. Share a vault directly on web](issues/56-share-direct.md)
- [57. Share from native apps](issues/57-share-native.md)
- [58. Remove a member and rotate the key](issues/58-revoke-and-rotate.md)
- [59. Leave a vault or transfer ownership](issues/59-leave-or-transfer.md)
- [60. Recover with a recovery key](issues/60-recovery-key.md)
- [61. Back up and restore all vaults](issues/61-backup-restore.md)
- [62. Schedule desktop backups](issues/62-scheduled-backup.md)

### F. Release

- [63. Meet web and desktop speed budgets](issues/63-performance-web-desktop.md)
- [64. Meet mobile and autofill budgets](issues/64-performance-mobile.md)
- [65. Release signed desktop builds](issues/65-release-desktop.md)
- [66. Release the extension](issues/66-release-extension.md)
- [67. Release Android](issues/67-release-android.md)
- [68. Release iOS](issues/68-release-ios.md)
- [69. Complete the security review](issues/69-security-review.md)

## Risks and open decisions

- **SQL sync redesign.** Its wire protocol changes. Tickets 17 and 20 must start on the new protocol.
- **Shared app experience.** `.scratch/shared-app-experience` improves the current UI and keeps the current formats and the one-vault Room binding. That work can land first. Tickets 03, 04, and 07 then replace the format and the binding. Keep its status and recovery UI.
- **Rust WebRTC.** No library is selected. Ticket 18 tests browser interoperation and mobile builds first. If no library passes, stop and return to this spec.
- **iOS extension memory.** If Argon2id at 48 MiB does not fit, lower the memory cost before the format freezes.
- **Accounts.** The bundle ID is `com.aicacia.passwordmanager`. The maintainer must still supply the Apple and Google developer accounts.

## References

- [Android credential providers](https://developer.android.com/identity/sign-in/credential-provider) and [Chrome third-party autofill](https://android-developers.googleblog.com/2024/10/chrome-3p-autofill-services.html)
- [Apple `ASCredentialProviderViewController`](https://developer.apple.com/documentation/authenticationservices/ascredentialproviderviewcontroller) and [one-time codes](https://developer.apple.com/documentation/authenticationservices/providing-one-time-passcodes-to-autofill)
- [Suspended iOS apps and file locks](https://developer.apple.com/forums/thread/655225) and [AutoFill memory limits](https://keepassium.com/articles/autofill-memory-limits/)
- [WebKitGTK WebRTC status](https://bugs.webkit.org/show_bug.cgi?id=274711)
- [Chrome native messaging](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging)
- [Tauri distribution](https://v2.tauri.app/distribute/)
