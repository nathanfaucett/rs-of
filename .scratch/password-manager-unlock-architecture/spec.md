# Password Manager Account Unlock Architecture

Status: ready-for-agent
Milestone: M2 — Single-Node encrypted synchronization (docs/goal.md)

## Problem Statement

The current password manager treats each vault as an isolated local database row derived directly from a single master password. It lacks an account-centric key hierarchy, an asymmetric key pair for secure sharing or organization delegation, and a clear separation between account session establishment and offline vault unlocking. Users cannot securely synchronize account-level credentials, share vault items, or configure alternative unlock methods without exposing or repeatedly deriving secrets directly from the master password.

## Solution

Restructure password manager authentication and key architecture to match production-grade offline-first principles:

1. **Decouple Login from Unlock**: Logging in authenticates the User to their Installation Sync Server via OIDC and synchronizes the encrypted Resource replica to the Device. Unlocking occurs locally after login, does not require network connectivity, and functions completely offline.
2. **Two-Tier Key Hierarchy in Memory**:
   - Master Password derives a Key Wrapping Key.
   - The Key Wrapping Key decrypts the symmetric Account Encryption Key into memory.
   - The central Account Encryption Key decrypts vault items, folders, and the User's asymmetric RSA key pair (used for item sharing, emergency access, and organization access).
3. **Memory Hygiene on Lock**: Locking the vault drops all references to the decrypted Account Encryption Key, the private RSA key, and all decrypted item snapshots from memory, returning the application to a locked state.

## User Stories

1. As a user, I want to log in to my account with my identity provider, so that my encrypted vault replica downloads to my device.
2. As a user, I want to unlock my vault while offline without network access, so that I can view my credentials anywhere.
3. As a user, I want my master password to decrypt a central account encryption key, so that changing my master password only re-wraps the account key rather than re-encrypting all vault items.
4. As a user, I want an asymmetric RSA key pair generated and encrypted by my account encryption key, so that other users and organizations can share items with me securely.
5. As a user, I want my account encryption key kept in memory only while the vault is unlocked, so that attackers cannot read my plaintext data when the vault is locked.
6. As a user, I want my vault items encrypted with the central account encryption key, so that all item CRUD operations use authenticated symmetric encryption.
7. As a user, I want the vault to lock automatically upon inactivity, so that unattended devices do not expose secrets.
8. As a user, I want manual locking to clear decrypted data and keys immediately, so that my session ends securely.
9. As a user, I want my RSA private key decrypted only when the vault is unlocked, so that cryptographic signing and decryption of shared items happen securely in memory.
10. As a user, I want the public portion of my RSA key pair stored in a readable format, so that other users can encrypt shared credentials for me.
11. As a user, I want alternative unlock mechanisms (such as PIN or biometric credentials) to wrap the same account encryption key, so that I can unlock using different factors without altering vault item ciphertexts.
12. As a user, I want invalid unlock attempts to fail cleanly without modifying stored ciphertext, so that my vault remains intact.
13. As a user, I want my account login state preserved across browser restarts while keeping the vault locked, so that I do not need to re-authenticate with the identity provider every time I open the app.
14. As a user, I want signing out of my account to detach synchronization and remove or invalidate decrypted local session keys, so that my remote session terminates safely.
15. As a user, I want the application to handle background synchronization while locked, so that remote ciphertext updates merge safely without requiring the vault to be unlocked.
16. As a user, I want clear feedback when master password decryption fails, so that I know my password was incorrect.
17. As a user, I want to export an encrypted backup that preserves the key envelope, so that I can recover my account and secrets in another client.
18. As a user, I want to restore an encrypted backup created under this key hierarchy, so that I can access all my historical credentials and RSA key pair.
19. As a user, I want folder metadata and custom field records encrypted using the same account encryption key, so that my entire vault structure remains confidential.
20. As a user, I want vault lock timeouts to be configurable and stored encrypted, so that my personal security preference remains protected.

## Implementation Decisions

### 1. Account and Unlock Separation

- The authentication layer manages OIDC tokens and Installation Sync Server communication independently of vault unlock state.
- Upon successful login, the application attaches the local SQLite database replica to the SDK for automatic synchronization.
- Vault state transitions between:
  - `LoggedOut`
  - `LoggedInLocked`
  - `Unlocking`
  - `LoggedInUnlocked`
- When offline, the app permits moving from `LoggedInLocked` to `LoggedInUnlocked` using local stored key envelopes.

### 2. Key Hierarchy and Cryptographic Envelopes

- **Key Derivation**: PBKDF2-SHA-512 (minimum 600,000 iterations) or Argon2id derives a 256-bit Key Wrapping Key (`MasterKey`) from the user's master password and a unique account salt.
- **Account Encryption Key (`AccountKey`)**: A randomly generated AES-256-GCM symmetric key. It is stored wrapped (encrypted) by `MasterKey` with a dedicated nonce.
- **Asymmetric Key Pair (`UserKeyPair`)**:
  - RSA-OAEP 2048-bit or 4096-bit key pair (or X25519/Ed25519 equivalent).
  - Public key is stored in standard exportable format (SPKI/JWK).
  - Private key is PKCS#8 encoded and encrypted with `AccountKey` using AES-256-GCM.
- **Item Encryption**: All records in `secrets`, `folders`, and `lock_settings` are encrypted using `AccountKey` with distinct random 96-bit nonces.

Prototype envelope shape:

```typescript
type AccountKeyEnvelope = {
  version: 1;
  kdf: {
    algorithm: "PBKDF2-SHA-512";
    iterations: number;
    salt: string; // base64
  };
  wrappedAccountKey: {
    ciphertext: string; // base64
    nonce: string; // base64
  };
  asymmetricKeys: {
    publicKey: string; // base64 SPKI
    encryptedPrivateKey: {
      ciphertext: string; // base64
      nonce: string; // base64
    };
  };
};
```

### 3. Memory Lifecycle and Locking

- `VaultHandle` maintains active references to:
  - Decrypted `AccountKey` (non-extractable `CryptoKey`).
  - Decrypted `UserKeyPair` private key (non-extractable `CryptoKey`).
  - Cached plaintext item and folder snapshots.
- On lock trigger (inactivity timeout, manual lock button, page visibility loss if configured, or browser navigation):
  - Inactivity timers are stopped.
  - Active handle references (`unlockedKey`, `privateKey`, snapshot caches) are set to `undefined`.
  - Open read/write transaction clients are closed.
  - View listeners are notified to discard all rendered and draft secret data.
  - The router navigates to the locked route or vault selector.

### 4. Database Schema Updates

- Add an `account_keys` table to store the `AccountKeyEnvelope`.
- Migrate or adapt the `vaults` table so that it points to the account identity and stores the account key envelope.
- Ensure synchronization publication journals track `account_keys` so that key rotations or device pairing synchronize encrypted envelopes safely.

## Testing Decisions

### What Makes a Good Test

Tests must verify external observable behavior across trust and lifecycle boundaries:
- Verification that local unlocking works when network connectivity is disabled.
- Verification that an incorrect master password leaves the vault in a locked state without corrupting storage.
- Verification that locking terminates access and subsequent read calls fail with "Vault is locked".
- Verification that secrets encrypted by one session are decrypted correctly after a lock-unlock cycle.
- Verification that the private RSA key decrypts payloads encrypted with the stored public key only after unlock.
- Verification that remote sync receives only ciphertexts and nonces, with no plaintext passwords or derived keys.

### Target Test Seams

The primary test seam is the **Vault Session Manager Seam** (`VaultHandle` and state coordinator interface).
This seam operates directly below the Svelte UI components and drives the database client, Web Crypto engine, and session transitions. Testing at this seam validates:
1. Account authentication attachment and detachment.
2. Master password key unwrapping and RSA key pair loading.
3. Offline unlock execution.
4. Memory wipe guarantees (handle invalidation and query rejection post-lock).
5. Storage persistence of encrypted rows.

### Prior Art

- `apps/password-manager/src/lib/vault/vault.test.ts`: Tests CRUD cycles, database schema consistency, and lock/unlock boundaries against headless browser Web Crypto and IndexedDB.
- `apps/password-manager/src/lib/vault/lock.test.ts`: Tests inactivity timers and lock event dispatching.
- `playwright.offline.config.ts`: End-to-end service worker and offline restart checks.

## Out of Scope

- Multi-party organization management UI and approval workflows (protocol envelope supported, UI deferred).
- Hardware security key (WebAuthn / FIDO2 / Passkey) PRF extension unlock (follow-up feature).
- Biometric biometric prompt integration on native platforms (browser Web Crypto scope only).
- Automatic legacy v1 vault database migration.

## Further Notes

- Web Crypto non-extractable keys (`extractable: false`) prevent JavaScript heap inspection attacks from retrieving raw symmetric key bytes.
- Garbage collection in browser JavaScript engines cannot guarantee zeroization of transient string memory; standard memory defense practices (dropping references, clearing buffers, freezing objects) must be strictly followed.
