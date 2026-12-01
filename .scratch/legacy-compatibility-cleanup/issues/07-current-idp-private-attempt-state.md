# 07: Restrict IdP setup and reset to current private-attempt state

**What to build:** IdP setup and reset accept one current inventory and Client-reference shape. Unsupported records cannot trigger version-dependent secret handling.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] Only the current inventory and Client-reference shapes are accepted.
- [x] Unsupported shapes fail without deleting, regenerating, or changing secrets and metadata.
- [x] Version-dependent reset deletion and old private-attempt fixtures are removed.
- [x] Compatibility-only tests are deleted and mixed tests retain only current behavior.
- [x] Focused owner tests prove current provisioning, exact retry, reset protection, and fail-closed rejection.

## Comments

Resolved. Only current inventory and Client-reference shapes are accepted; unsupported state remains unchanged. Owner provisioning/reset tests passed, including both final negative tests. The separate forged-receipt failure remains recorded.
