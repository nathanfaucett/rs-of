# 13: Remove duplicate generated Storage contracts

**What to build:** Repository generators produce one current Storage model and Rust API client surface. Legacy generation and generated artifacts are deleted after all consumers have moved.

**Blocked by:** 12 — Move Storage consumers to the current generated contract

**Status:** ready-for-agent

- [ ] Legacy Storage generation, rewrite rules, and preserved-artifact expectations are removed.
- [ ] Duplicate generated models and client artifacts are deleted through the repository generator workflow.
- [ ] OpenAPI and generated-client checks produce and validate one Storage surface.
- [ ] No manual edits to generated files or new compatibility aliases are introduced.
- [ ] Real-owner Rust and TypeScript builds and affected contract tests pass.
