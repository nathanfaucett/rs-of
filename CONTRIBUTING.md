# Contributing

## Start here

Read in this order:

1. [README](README.md) for current support and repository layout.
2. [Product goal](docs/goal.md) for the north-star workflow and priorities.
3. [Target architecture](docs/architecture.md) for ownership boundaries.
4. [Glossary map](GLOSSARY-MAP.md) and the documents for the context you change.

Target architecture and current implementation are different document types. Do not present a target as delivered behavior.

## Canonical sources

All changes land in `nathanfaucett/rs-of`. Do not edit or build sibling `ofdb`, `ofnet`, or `offs` checkouts as part of normal development. Do not manually copy changes between mirrored source trees.

Generated files must come from their checked-in generators and existing package scripts. Do not hand-edit generated OpenAPI clients or WASM output.

## Toolchain

- Rust: `rust-toolchain.toml`; minimum language compatibility is in `Cargo.toml`.
- Node: `.nvmrc`.
- pnpm: the version in the root `package.json`.
- WASM work: `wasm-pack` and the `wasm32-unknown-unknown` target.
- Browser package tests: Chromium where a package Playwright or Vitest browser suite requires it.

Install JavaScript dependencies from the repository root:

```bash
pnpm install --frozen-lockfile --ignore-scripts
pnpm rebuild wasm-pack
```

## Change workflow

1. Identify the user outcome and milestone.
2. Read the relevant context contract and existing tests.
3. Make the smallest complete change at the owning boundary.
4. Update current documentation, generated contracts, and tests in the same change.
5. Delete code and documentation made obsolete by the change. Do not leave parallel legacy guidance.
6. Run focused checks, then the required broader checks for the change's risk.

Root-cause fixes are preferred. Rewriting is not a default requirement. Public APIs, persisted data, and wire protocols need an explicit compatibility or migration decision; do not silently discard User data or retain unbounded compatibility glue.

Use the tracked local Markdown issue tracker in `.scratch/` for durable work and milestones. See `docs/agents/issue-tracker.md`. Use `.tmp/` for temporary agent analysis, generated reports, and evidence. Stable documentation must not depend on `.scratch` or `.tmp`.

## Documentation contract

- `README.md`: current support and one canonical entry path.
- `docs/goal.md`: target outcomes, priorities, and non-goals.
- `docs/architecture.md`: accepted target ownership and system design.
- Context design documents: current contracts and constraints for that context.
- OpenAPI: HTTP routes and payloads.
- Rustdoc and TypeScript declarations: API signatures.
- CI evidence: GitHub Actions logs and artifacts tied to a specific commit or run.

Do not duplicate route tables, method inventories, or implementation-status tables across documents.

Each directory with a `Cargo.toml` or `package.json` needs a `README.md`. CI runs `pnpm check:docs`. Run it after `pnpm frontend:prepare`. It checks README coverage, local links and heading anchors, the recipe, script, package and target names in shell examples, and the types of TypeScript and Svelte examples in READMEs and `docs/`. Each error names the check, the file, and the line. It does not run examples. Run changed examples yourself. Use a `text` fence for signatures and pseudocode.

## Validation by change

| Change               | Required focused checks                                           | Broader checks when behavior or risk requires                                |
| -------------------- | ----------------------------------------------------------------- | ---------------------------------------------------------------------------- |
| Documentation only   | `git diff --check`, `pnpm check:docs`                             | Render or execute changed examples where practical                           |
| Rust crate           | Focused crate tests, `cargo fmt --all -- --check`, focused Clippy | `just test` (workspace plus curated feature sets)                            |
| TypeScript package   | Filtered build, test, lint, and type check                        | `pnpm check`, `pnpm lint`, `pnpm test`, dependent package checks             |
| Public HTTP contract | OpenAPI export, generation, and SDK builds                        | Local unified composition and owner process tests                            |
| Browser/WASM         | Filtered WASM build and package browser tests                     | `pnpm test:browser` (package suites run in CI), supported browser matrix     |
| Deployment/lifecycle | Focused process tests                                             | Independent Create, restart, and Device admission and platform qualification |

Validate new code with tests that run it. The CI pipeline runs the CRAP check, so you do not need a local CRAP run. It fails when the score of a function rises above the last result from `main`.

Do not claim a check passed unless you ran it or can link to a specific CI result. Record unrun or failed qualification explicitly.

Inspect current CI runs and failed-step logs with:

```bash
gh run list
gh run view --log-failed
```

Useful commands:

```bash
just build
just test
just clippy
pnpm check
pnpm lint
pnpm test
pnpm test:browser
pnpm frontend:prepare
pnpm packages:prepare
```

Run `pnpm packages:prepare` after a change under `packages/` and before frontend `check`, `test`, or `dev`. Consumers resolve their workspace dependencies from generated output, so a stale `dist/`, `esm/`, or `types/` directory breaks at runtime and type-check time. The command runs the `build` task of each package with Turborepo: it builds only packages whose inputs changed, builds dependencies first, and restores the rest from a local cache in `.turbo/cache`. It needs `wasm-pack`, because the WASM packages `sql`, `kv`, `file-system`, and `net` are part of the same graph. No remote cache is used.

For an affected package, run its `lint`, `check`, `test`, and `build` scripts through `pnpm --filter <package> run <script>`. Use `lint:fix` only for safe Biome fixes. `pnpm check` covers all TypeScript, Svelte, example, and service type checks. `pnpm lint` checks the full tree with Biome and fails on warnings. Run whole-package checks before completion; changed-file checks do not prove dependent code is safe. Do not suppress broad error classes or use unsafe automatic fixes.

Put package-local scripts under that package. Keep `scripts/` for cross-package or cross-crate tooling only.
