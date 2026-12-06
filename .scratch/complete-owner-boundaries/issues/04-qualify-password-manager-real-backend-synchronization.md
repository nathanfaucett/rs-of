# 04: Qualify Password Manager synchronization against a real backend

**What to build:** A Password Manager User can sign in through the real application, synchronize an encrypted vault automatically, restore it in a clean browser profile, and merge independent offline histories. Add public product acceptance against a real owner composition with fresh state. Inspect remote rows and isolated server persistence for ciphertext and forbidden plaintext. Prove that browser synchronization needs no Device Selection and that sign-out stops exchange without deleting local vaults. Update support claims only from the observed results.

**Blocked by:** 03 — Use one unversioned Password Manager format.

**Status:** ready-for-agent

- [ ] The test starts the real owner composition and completes setup and sign-in through public operations and the real application.
- [ ] First upload is proven by remote authorized reads and persistence inspection, not by attachment or sync-status notices.
- [ ] Remote evidence contains encrypted envelopes and contains neither unique plaintext secret markers nor the master password.
- [ ] Later edits produce changed remote ciphertext and remain free of forbidden plaintext.
- [ ] A clean browser profile restores the vault and unlocks it with the existing master password.
- [ ] Independent offline histories, including edits and deletions, converge with valid encrypted envelopes and correct restored records.
- [ ] The complete scenario runs without creating Device Selection.
- [ ] Sign-out stops synchronization, local vaults remain usable, and later sign-in reuses the same unversioned Resource.
- [ ] Current documentation records the exact qualification and excludes production password-manager, durable replay, continuous delivery, and two-Device native convergence claims.
