# 13: Remove duplicate generated Storage contracts

**What to build:** Repository generators produce one current Storage model and Rust API client surface. Legacy generation and generated artifacts are deleted after all consumers have moved.

**Blocked by:** 12 — Move Storage consumers to the current generated contract

**Status:** ready-for-agent

**Work status:** resolved

- [x] Legacy Storage generation, rewrite rules, and preserved-artifact expectations are removed.
- [x] Duplicate generated models and client artifacts are deleted through the repository generator workflow.
- [x] OpenAPI and generated-client checks produce and validate one Storage surface.
- [x] No manual edits to generated files or new compatibility aliases are introduced.
- [x] Real-owner Rust and TypeScript builds and affected contract tests pass.

## Comments

Resolved. Generator produces one Storage surface and atomically removes/restores legacy paths on failure. Full generator suite, OpenAPI check, Storage 37, and TypeScript 38 tests passed.
