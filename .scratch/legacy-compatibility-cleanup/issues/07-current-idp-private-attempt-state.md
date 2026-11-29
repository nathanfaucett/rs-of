# 07: Restrict IdP setup and reset to current private-attempt state

**What to build:** IdP setup and reset accept one current inventory and Client-reference shape. Unsupported records cannot trigger version-dependent secret handling.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Only the current inventory and Client-reference shapes are accepted.
- [ ] Unsupported shapes fail without deleting, regenerating, or changing secrets and metadata.
- [ ] Version-dependent reset deletion and old private-attempt fixtures are removed.
- [ ] Compatibility-only tests are deleted and mixed tests retain only current behavior.
- [ ] Focused owner tests prove current provisioning, exact retry, reset protection, and fail-closed rejection.
