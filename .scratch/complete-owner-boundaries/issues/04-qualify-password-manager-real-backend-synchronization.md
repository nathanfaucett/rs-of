# 04: Qualify Password Manager synchronization against a real backend

**What to build:** A Password Manager User can sign in through the real application, synchronize an encrypted vault automatically, restore it in a clean browser profile, and merge independent offline histories. Add public product acceptance against a real owner composition with fresh state. Inspect remote rows and isolated server persistence for ciphertext and forbidden plaintext. Prove that browser synchronization needs no Device Selection and that sign-out stops exchange without deleting local vaults. Update support claims only from the observed results.

**Blocked by:** 03 — Use one unversioned Password Manager format.

**Status:** ready-for-agent
**Work status:** resolved

- [x] The test starts the real owner composition and completes setup and sign-in through public operations and the real application.
- [x] First upload is proven by remote authorized reads and persistence inspection, not by attachment or sync-status notices.
- [x] Remote evidence contains encrypted envelopes and contains neither unique plaintext secret markers nor the master password.
- [x] Later edits produce changed remote ciphertext and remain free of forbidden plaintext.
- [x] A clean browser profile restores the vault and unlocks it with the existing master password.
- [x] Independent offline histories, including edits and deletions, converge with valid encrypted envelopes and correct restored records.
- [x] The complete scenario runs without creating Device Selection.
- [x] Sign-out stops synchronization, local vaults remain usable, and later sign-in reuses the same unversioned Resource.
- [x] Current documentation records the exact qualification and excludes production password-manager, durable replay, continuous delivery, and two-Device native convergence claims.

## Comments

- `test:sync` starts a fresh `unified-server` owner composition and completes setup and sign-in through the Management and Password Manager UIs. Authorized Storage SQL reads prove first upload, changed ciphertext, restore, and offline merge. The test inspects server persistence for raw marker secrets and the master password.
- Separate Chromium profiles restore the same Resource, make an offline password edit and an offline Trash deletion, then reconnect. A third clean profile unlocks the merged vault and verifies the edited password and deleted item. The test observes no Device Selection API request.
- Sign-out leaves local vault data usable. A local edit made while signed out does not change remote SQL rows or increase app token exchanges. Later sign-in synchronizes that edit to the same Resource ID.
- Passed: `pnpm --filter @ofsdk/password-manager test:sync` (1 real-backend test), `pnpm --filter @ofsdk/password-manager test:offline` (3 tests), `pnpm --filter @ofsdk/password-manager test` (16 files, 130 tests), `pnpm --filter @ofsdk/password-manager check` (0 diagnostics), and `pnpm --filter @ofsdk/password-manager lint`.
- Qualification remains limited to the local owner composition in Chromium. This is not production password-manager qualification, continuous delivery, durable replay, other-browser support, or native two-Device convergence. On shutdown, the server logs an Iroh endpoint-close warning; the process exits and no test server remains running.
