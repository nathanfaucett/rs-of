# Build script orchestration

Status: needs-triage

## User outcome

A maintainer runs one command to build all frontend dependencies. Build steps
run in parallel where they can. No CI job fails because a build step is missing
from the shared build chain. No cargo command pays for TypeScript builds it does
not need.

## Context

The repository has 22 workspace projects. Root scripts chain many
`pnpm --filter` calls with `&&`. Each `pnpm` call is a separate task graph, so a
chain serializes work that has no dependency between the steps.

## Decisions

- `frontend:prepare` runs five waves. Each wave is one `pnpm --filter` call.
  pnpm orders the tasks inside a wave by the workspace dependency graph.
  1. `@ofsdk/sql` and `@ofsdk/file-system` build (WASM and TypeScript).
  2. All TypeScript clients build with `build:esm` in one call. pnpm runs
     `@ofsdk/idp-client` before `@ofsdk/storage-client` and `@ofsdk/oidc-client`
     by default graph order.
  3. `@ofsdk/sdk` builds. The filter selects only the SDK package, so the
     clients' browser bundles are not built again.
  4. `@ofsdk/ui` and `@ofsdk/svelte-headless` run the new `package` script
     (`svelte-kit sync && svelte-package`). `prepack` reuses it and adds
     `publint`.
  5. The three apps run their existing `prepare` script (`svelte-kit sync`).
- A package that has test input inside its own build output builds before its
  tests. `@ofsdk/kv` gets `pretest: pnpm run build`. `@ofsdk/net` builds its WASM
  package inside `check`, because its type check reads the generated package.
- Every TypeScript client exposes `build:esm`. `@ofsdk/storage-sync-client` and
  `@ofsdk/signaling-client` route `build` through the new `build:esm`.
- Scripts with no caller are deleted. `packages:build` and the `build:all`
  aliases in `@ofsdk/sql` and `@ofsdk/kv` are removed.
- Each app keeps one install hook. `postinstall` is deleted; `prepare` stays.
- `apps:desktop` filters `@ofsdk/app`, the only app with a `desktop` script.
- Cargo recipes (`just test`, `just crap`, `just cov`) no longer depend on
  `sdk-build`. No Rust code invokes pnpm, npm, or node.
- The OpenAPI CI job builds the SDK once, after client generation.

## Non-goals

- No package renaming, no dependency changes, no test or source changes.
- No milestone link. This work is tooling only and does not advance the product
  path in `docs/goal.md`.
- CI job layout and job concurrency stay as they are.

## Acceptance checks

- `pnpm frontend:prepare` succeeds from a clean checkout.
- `pnpm --filter @ofsdk/kv run test` succeeds without any prepare step.
- `pnpm check` succeeds for all 22 projects.
- `pnpm sdk:build` succeeds.
- `pnpm --filter "./apps/*" run check`, `build`, and `test` succeed.
- The Browser suites CI job passes for SQL, KV, and SDK packages.
