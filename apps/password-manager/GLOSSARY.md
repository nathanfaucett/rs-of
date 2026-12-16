# Password Manager

## Language

**User identity keypair**:
A User's public and private keys for access to vault keys. The User's master password protects the private key.

**Protected vault key**:
A vault key encrypted for one **User identity keypair** and bound to that vault.

**Invite state**:
A grant's stage in the shared-vault workflow: pending before key submission, keyed after member key submission, ready after the owner supplies the **protected vault key**, or claimed after the member accepts.
