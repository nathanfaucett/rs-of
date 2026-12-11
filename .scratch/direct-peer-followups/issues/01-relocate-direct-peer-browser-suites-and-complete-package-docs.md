# 01: Relocate direct peer browser suites and complete package docs

**What to build:** The direct peer browser test suites live next to the packages they test and run the way every other package browser suite runs. The SDK peer suite and the owners composition suite move into the SDK package's own browser-tests directory, each with a package-level Playwright config and a `test:browser` script following the SQL and KV package convention, so the workspace test runner executes them through package scripts. The top-level directories that currently hold them are deleted. The SDK transport documentation and every README command that referenced the old locations point at the new home, and the signaling client appears in the package map tables as a private workspace package. Both suites reuse the existing static test server used by package browser tests through a package-aware reference instead of a raw relative escape hatch. This is a pure move: suite behavior and coverage do not change.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] The SDK peer suite and the owners composition suite pass through their package scripts from a clean checkout
- [ ] The workspace test runner (`pnpm -r run test`) includes both suites exactly once
- [ ] The top-level direct peer browser test directories are deleted
- [ ] The SDK transport documentation and README commands reference the suites' new home and the documented commands work
- [ ] The package map tables list the signaling client as a private workspace package with no dependencies
- [ ] No suite behavior or coverage changed versus the relocated originals
