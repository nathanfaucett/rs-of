# 01: Relocate direct peer browser suites and complete package docs

**What to build:** The direct peer browser test suites live next to the packages they test and run the way every other package browser suite runs. The SDK peer suite and the owners composition suite move into the SDK package's own browser-tests directory, each with a package-level Playwright config and a `test:browser` script following the SQL and KV package convention, so the workspace test runner executes them through package scripts. The top-level directories that currently hold them are deleted. The SDK transport documentation and every README command that referenced the old locations point at the new home, and the signaling client appears in the package map tables as a private workspace package. Both suites reuse the existing static test server used by package browser tests through a package-aware reference instead of a raw relative escape hatch. This is a pure move: suite behavior and coverage do not change.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] The SDK peer suite and the owners composition suite pass through their package scripts from a clean checkout
- [x] The workspace test runner (`pnpm -r run test`) includes both suites exactly once
- [x] The top-level direct peer browser test directories are deleted
- [x] The SDK transport documentation and README commands reference the suites' new home and the documented commands work
- [x] The package map tables list the signaling client as a private workspace package with no dependencies
- [x] No suite behavior or coverage changed versus the relocated originals

## Comments

- Pure move: both suites moved with 100% similarity to `packages/sdk/browser-tests/` (`peer.pw.mjs`, `owners.pw.mjs`); `tests/direct-peer-sdk` and `tests/direct-peer-owners` are deleted. Each suite keeps its own package-level Playwright config (`playwright.config.ts`, `playwright.owners.config.ts`) and `test:browser` script; the SDK `test` script runs each suite exactly once, so `pnpm -r run test` includes them through package scripts.
- Both suites reuse the SQL package static server. `packages/sql/browser-tests/server.mjs` honors `TEST_SERVER_ROOT`, and the SDK configs start the server through the owning package (`pnpm --filter @ofsdk/sql exec node browser-tests/server.mjs`) with the repository root passed absolutely from the SDK package location, replacing the old `cwd: "../.."` escape hatch.
- Validation: `pnpm --filter @ofsdk/sdk run test:browser` (20 Chromium tests), `run test:browser:owners` (2 Chromium tests), and `CI=1 pnpm --filter @ofsdk/sdk run test` (136 vitest plus both suites, each once) passed with the real loopback `signaling-server` process. `packages/README.md` lists `@ofsdk/signaling-client` as a private workspace package with no dependencies. Affected dependents `packages/sql` (78 browser tests) and `packages/kv` (4 browser tests) pass with the server change; biome check and the SDK/SQL `tsc` checks pass; `pnpm install --frozen-lockfile` passes.
