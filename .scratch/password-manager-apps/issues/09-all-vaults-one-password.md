# 09. Sync every vault with one master password

Status: ready-for-agent

Blocked by: [03](03-web-and-extension-cutover.md), [08](08-native-direct-sync.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User approve a new device once and then see every personal vault there, with the same master password.

## Acceptance checks

- [ ] One pairing syncs all of the User's vaults. The User can exclude a vault on a device.
- [ ] A vault that is created, renamed, or deleted on one device changes on the others. Deletion needs confirmation on the device that starts it.
- [ ] Pairing a personal device transfers the encrypted identity. It never replaces a different identity without an explicit choice.
- [ ] A device with existing local vaults can join. Its vaults move to the User's identity with no lost items.
- [ ] Linking an account uses the same identity and master password. The account password conflict state is removed.
- [ ] A master password change reaches every device. An offline device accepts the old password only until it syncs. Two concurrent changes have one deterministic result and never leave a device that cannot unlock.
- [ ] A vault with Storage sync and a vault with direct sync can exist on the same device. A vault can use both paths.
- [ ] Web, extension, and desktop pass the same three-device test.

## Scope and non-goals

Owns the personal device trust model, the vault list, and identity transfer. Update the direct sync scope directly; do not keep the one-vault binding.

## Current evidence

`vault-binding.ts` stores one `databaseName` for each profile. `session.ts` tracks `conflictingAccounts`. Identity transfer occurs only for a Room that is created while signed out.
