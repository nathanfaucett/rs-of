# 01: Keep seeded OAuth Clients in test launchers

Status: ready-for-agent

Work status: implementation complete; normal-Installation browser qualification open

**What to build:** Run Password Manager against both a normal Installation and a seeded test Installation without baking fixture identity into the Application. Delete the fixture branch from app configuration; supply explicit fixed OAuth Client settings from the test launcher.

**Blocked by:** None (can start immediately).

- [ ] Normal startup discovers the Node and supports dynamic Client registration without fixture defaults.
- [x] The seeded browser fixture signs in with its configured fixed OAuth Client. Explicit fixed-client deployment settings remain supported.
- [x] Remove app-owned seeded launch logic and stale docs; do not leave two fixture configuration paths.

## Comments

The seeded browser suite passed. The normal-Installation Create flow passed once, but two other Create/Join scenarios timed out while waiting for `/setup/node`; normal-Installation browser qualification remains open.
