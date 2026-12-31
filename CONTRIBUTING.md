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

Install dependencies and build the frontend packages from the repository root:

```bash
just setup
```

Run `just doctor` first. It reports missing tools and system libraries.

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

| Change               | Required focused checks                       | Broader checks when behavior or risk requires                                |
| -------------------- | --------------------------------------------- | ---------------------------------------------------------------------------- |
| Documentation only   | `git diff --check`, `pnpm check:docs`         | Render or execute changed examples where practical                           |
| Rust crate           | `just test <crate>`, `just check <crate>`     | `just test-rust` (workspace plus curated feature sets)                       |
| TypeScript package   | `just test <package>`, `just check <package>` | `just check-web`, `just test-web`                                            |
| Public HTTP contract | `just openapi`, `just openapi-check`          | Local unified composition and owner process tests                            |
| Browser/WASM         | `just test <package>`                         | `just test-browser`, `just test-extension`, `just test-sync`                 |
| Deployment/lifecycle | Focused process tests                         | Independent Create, restart, and Device admission and platform qualification |

Validate new code with tests that run it. The CI pipeline runs the CRAP check, so you do not need a local CRAP run. It fails when a change adds a function with a score above 30, or makes an edited function above 30 more complex.

Do not claim a check passed unless you ran it or can link to a specific CI result. Record unrun or failed qualification explicitly.

Inspect current CI runs and failed-step logs with:

```bash
gh run list
gh run view --log-failed
```

`just` is the entry point for local work and CI. Run `just` to list the recipes.

```bash
just doctor                 # Report missing tools and libraries
just setup                  # Install dependencies and build the frontend packages
just check                  # Formatting, lint, and types
just check @ofsdk/sdk       # Lint and type-check one package
just check ofdb-btree       # Format check and Clippy for one crate
just test                   # All package, app, Rust, and browser suites
just test @ofsdk/sdk        # One package
just test idp-service --features ofdb,local-private-keys
just ci                     # Every check CI requires, except image, desktop, and mobile builds
```

Apps and packages resolve their workspace dependencies from generated output (`dist/`, `esm/`, `types/`, `pkg/`). The `just` recipes and the root `check` and `test` scripts rebuild stale output first. Before you run a script inside one package, run `pnpm packages:prepare` yourself.

Turborepo builds only packages whose inputs changed, builds dependencies first, and restores the rest from a local cache in `.turbo/cache`. No remote cache is used; in CI, the `packages` job builds once and passes this cache to the other jobs. It also skips a type check whose inputs did not change; it always runs tests. The WASM packages `sql`, `kv`, `file-system`, and `net` compile Rust crates outside their package directory. When one of those crates gains a workspace dependency, add its directory to the `inputs` in the package's `turbo.json`, or Turborepo restores stale WASM.

`just test-net-wasm` needs Chrome and public relays, so CI does not run it.

For an affected package, run its `lint`, `check`, `test`, and `build` scripts through `pnpm --filter <package> run <script>`. Use `lint:fix` only for safe Biome fixes. `pnpm check` covers all TypeScript, Svelte, example, and service type checks. `pnpm lint` checks the full tree with Biome and fails on warnings. Run whole-package checks before completion; changed-file checks do not prove dependent code is safe. Do not suppress broad error classes or use unsafe automatic fixes.

Put package-local scripts under that package. Keep `scripts/` for cross-package or cross-crate tooling only.
