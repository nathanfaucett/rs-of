# AGENTS.md

## Required reading

Read in this order before planning:

1. `README.md` for current support.
2. `docs/goal.md` for the north-star workflow and priorities.
3. `docs/architecture.md` for accepted target boundaries.
4. `GLOSSARY-MAP.md` and the relevant context documents.

Do not present target architecture as current behavior. Generated OpenAPI and current source establish implemented contracts. Stable documentation must not link to `.scratch` or `.tmp`.

## Compatibility

This project is unreleased. Break APIs freely. Do not add compatibility shims, legacy paths, or dual implementations. Delete and rewrite instead of preserving old behavior.

Keep every protocol, wire format, digest domain, and persisted format that we own at version 1. When one changes, change it in place and do not increment the version. Do not put version numbers in names, for example `OfdbSqlV10`.

Libraries can support migrations and schema versions as features. In our apps and services, edit the existing migration or schema file in place instead of adding a new version. Resetting local development data is expected.

## Agent skills

### Issue tracker

Tracked issues and specifications use local Markdown files under `.scratch/`. See `docs/agents/issue-tracker.md`.

### Triage labels

Use the five canonical triage labels. See `docs/agents/triage-labels.md`.

### Domain docs

Use the multi-context layout rooted at `GLOSSARY-MAP.md`. See `docs/agents/domain.md`.

## Source ownership

`nathanfaucett/rs-of` is canonical. Never require sibling `ofdb`, `ofnet`, or `offs` checkouts or manually mirror changes into another source tree.

## Changes

- Fix root causes at the owning context. Reuse existing public interfaces and libraries.
- Make the smallest complete change for the user outcome.
- Delete code and documentation made obsolete by the change; do not leave parallel legacy guidance.
- Do not rewrite by default. Preserve working behavior unless the task requires a contract change.
- Make an explicit compatibility/migration decision for persisted data, public APIs, and wire protocols.
- Update current docs, generated contracts, and tests with behavior changes.
- Use the tracked local Markdown issue tracker for durable work. See `docs/agents/issue-tracker.md`. Use `.tmp/` for temporary analysis, generated reports, and evidence. Stable docs must not link to `.scratch` or `.tmp`.

## Rust conventions

- Default to `no_std`; enable `std` only when required.
- Use explicit imports and minimal dependencies. Order std/core/alloc, external, then internal imports.
- Keep `lib.rs` and `mod.rs` thin. Put implementation in sibling modules.
- Use only `pub` or private visibility; re-export public API from the crate/module root.
- Dependencies use `major.minor`, full table form, `default-features = false`, and only required features.
- Use `expect("clear invariant message")` instead of `unwrap()`.
- Follow `rustfmt` and Clippy. Do not add comments that restate code.

## Web conventions

- Tailwind reads class names from source text. A class name that a variable or a template builds at run time never reaches the scanner, so its CSS is never generated and the element silently loses its style. Write every class name as a literal.
  - Wrong: `{breakpoint}:flex-row` inside a `class` attribute, `` `text-${tone}-600` ``, `` `p-${pad}` ``.
  - Right: a value chooses between whole class names, for example `const shellRow = breakpoint === "lg" ? "lg:flex-row" : "md:flex-row";`.

## Documentation

- Keep glossaries limited to domain definitions.
- Keep HTTP routes/payloads in OpenAPI and API signatures in Rustdoc/TypeScript declarations.
- Keep current behavior and target design separate. Keep commit-specific evidence in CI records.
- Avoid duplicated route tables, source inventories, and manually maintained status tables.

## Validation

Use focused tests while working. Select final validation by change and risk; see `CONTRIBUTING.md`.

- Rust behavior: focused tests plus the curated feature sets (`just test-rust`) and Clippy.
- TypeScript: filtered build, test, lint, and type check, then affected dependents.
- Public contracts: OpenAPI/generated-client checks and real-owner tests.
- Browser or synchronization behavior: package browser tests plus local composition or system process tests; unit tests alone are insufficient.

Never claim an unrun check passed. Record failures and qualification limits.
