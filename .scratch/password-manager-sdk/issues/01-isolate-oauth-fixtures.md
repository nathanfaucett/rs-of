# 01: Keep seeded OAuth Clients in test launchers

Status: ready-for-agent

Work status: resolved

**What to build:** Run Password Manager against both a normal Installation and a seeded test Installation without baking fixture identity into the Application. Delete the fixture branch from app configuration; supply explicit fixed OAuth Client settings from the test launcher.

**Blocked by:** None (can start immediately).

- [ ] Normal startup discovers the Node and supports dynamic Client registration without fixture defaults.
- [ ] The seeded browser fixture signs in with its configured fixed OAuth Client. Explicit fixed-client deployment settings remain supported.
- [ ] Remove app-owned seeded launch logic and stale docs; do not leave two fixture configuration paths.

## Comments

The seeded browser suite passed. The fresh-Installation Portless workflow was not rerun during final integration.
