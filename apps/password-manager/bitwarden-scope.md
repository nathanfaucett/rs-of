# Password Manager scope beyond Bitwarden transfer

Password Manager is a development reference app, not a production password manager or a Bitwarden replacement. Follow the [product goal](../../docs/goal.md): first prove local encrypted vault use, recovery, and synchronization for one User on two Devices. Keep cross-User sharing narrow. [Bitwarden transfer](README.md#bitwarden-transfer) is file exchange, not service interoperability.

## Sharing and revocation

**Current:** In the web app, the owner invites another User in the same Application by sign-in subject. The member uses their own master password to accept and unlock the shared vault. The vault stays in the owner's namespace. A Storage Resource Grant gives the member read-only or read-write access; it does not give them a Management Role, Device approval, or Selection. A read-only member can make a local edit, but Storage rejects the write and the app keeps the edit locally. After Storage learns of a grant revocation, it denies later exchange. The member can still unlock the copy already delivered. See [Shared vaults](README.md#shared-vaults).

**Next:** Keep the existing owner-to-member flow and qualify it in local Chromium against a fresh Unified Node. Use two profiles to check invite and claim, unlock with the member's password, convergence with read-write access, refusal of a read-only write, and refusal of a later exchange after revocation while the local copy still opens. Test native Device revocation separately: it blocks later native exchange when learned and does not revoke a member's Resource Grant. Do not promise immediate global revocation, remote erasure, key rotation on revoke, or coverage of every revocation race. Organizations, groups, collections, and item or folder permissions are out of scope.

## Reports and TOTP

- **Reports:** No vault health reports in this scope. Defer password reuse and strength reports, breach lookups, and organization reporting. Do not send vault data to a reporting service.
- **TOTP:** Keep transfer only. Personal Bitwarden JSON and CSV preserve the login TOTP value as data. The login editor does not expose the value and preserves it on edit. Keep format round-trip and edit-preservation tests. TOTP setup, QR enrollment, code generation, display, copy, and autofill are out of scope.

## Platform bounds

- **Web:** Use desktop Chromium as the reference test platform for local vault use, signed-in Storage sync, and the sharing workflow above. Keep responsive layouts, but do not infer mobile browser or other desktop browser support from them.
- **Extension:** Keep the existing unpacked Chromium Manifest V3 target and its separate [extension checks](README.md#chrome-extension). It has its own local vault and signed-in Storage sync. Shared-vault grants are managed on the web. Do not extend this scope to store distribution, other browsers, or extension sharing.
- **Native desktop:** Do not add a native Password Manager app. The [Linux native replication scenario](README.md#signed-in-storage-synchronization) uses the web client with Unified Nodes. It is not qualification of a desktop Password Manager build.
- **Mobile:** Do not add iOS or Android apps, OS autofill, or a mobile support claim. Qualify each platform separately before naming it as supported.

Focused tests do not replace a passing named platform workflow. Use the [existing app checks](README.md#checks) and CI results to assess qualification.
