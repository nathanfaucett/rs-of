# 08: Structured error categories across wrappers

**What to build:** application logic can branch on failure category instead of parsing message text. TypeScript wrapper errors carry the structured categories the Rust facades expose (validation, rejected, unsupported, limit exceeded, storage, and the existing timeout/connect/transport/internal classes), mapped in the WASM bindings rather than inferred from messages. The structured migration error detail is made consistent with the unified model. Unknown-commit-outcome semantics are preserved.

**Blocked by:** 01 (KV consumed transaction returns typed error)

**Status:** ready-for-agent

Work status: resolved

- [ ] Wrapper error objects expose category fields covering the Rust facade categories; no message-text parsing is needed by consumers.
- [ ] Migration errors use the same category vocabulary as other query errors.
- [ ] Browser tests assert categories on real failures through the public wrappers, not messages.
- [ ] All three packages pass build, type check, lint, and browser tests; SDK and application error handling still passes their suites.
- [ ] Error text that may contain secrets remains excluded from structured detail, matching the facades' existing disclosure rules.

## Comments

Wrapper suites passed with assertions on structured categories. SQL and KV Chromium suites passed again after review. The full app sync gate is not qualified.
