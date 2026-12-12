# 01: Consolidate build scripts and fix the browser suite build gap

Status: needs-triage
Work status: resolved

## User outcome

`pnpm frontend:prepare` builds every frontend dependency in dependency order
with maximum parallelism. Every package that needs its own build output for
`check` or `test` builds it itself. CI needs no build steps that live outside
the package scripts.

## What to build

See `../spec.md`. The change touches only `package.json` scripts, the CI
workflow, and the `justfile`.

## Acceptance checks

- Browser suites CI job is green for SQL, KV, and SDK packages.
- `pnpm frontend:prepare` succeeds and finishes in fewer serial steps than
  before.
- `pnpm check`, `pnpm lint`, and `pnpm sdk:build` succeed.

## Current evidence

- CI run `49020838469` on `main` (`6e4871f1`) failed in the Browser suites job.
  `@ofsdk/kv` failed with `Failed to fetch dynamically imported module:
  http://127.0.0.1:8092/esm/index.js`. Nothing built the KV package.
- Local evidence after the fix:
  - `pnpm --filter @ofsdk/kv run test` passes 4 tests after the KV `esm`,
    `types`, `browser`, and `pkg` directories are deleted first.
  - `pnpm frontend:prepare` completes all five waves.
  - `pnpm check` passes all 22 projects.
  - `pnpm sdk:build` passes.
- Qualification limit: the SDK browser suites that need `SIGNALING_SERVER_BIN`
  are not run locally. The Rust binary `target/debug/signaling-server` is not
  built on this machine.

## Dependencies

None. CI image and cargo setup are unchanged.
