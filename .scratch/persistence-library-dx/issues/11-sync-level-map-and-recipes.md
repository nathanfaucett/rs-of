# 11: Sync level map and recipes

**What to build:** a developer can choose the correct integration level and entry point from one document. A synchronization level map documents the four levels and their ownership: Rust facade (history validation, staging, atomic apply), TypeScript wrapper (the same session over caller byte frames), SDK (authorization, transport, scheduling, receipts), application (data format, validation, consent, wakeups). It states that transport, peer selection, admission, and scheduling are caller-owned at every level, and that local subscriptions do not observe remote-only writes. Recipes show the same exchange at Rust, wrapper, and SDK level, plus the application bootstrap pattern (schema initialization, validation, commit subscription, sync attachment) already proven by the reference applications. Documentation only; no new package or shared local-store abstraction.

**Blocked by:** 06 (Unified sync interop)

**Status:** ready-for-agent

Work status: resolved

- [ ] The level map names each level's responsibilities and caller-owned concerns, including remote-wakeup and subscription limits.
- [ ] One recipe shows the same exchange at Rust facade, TypeScript wrapper, and SDK level using the unified interop.
- [ ] The application bootstrap recipe documents schema initialization, validation, commit subscription, and sync attachment without introducing a new abstraction.
- [ ] Recipes match the current public API and the reference applications' actual behavior; current-behavior and target-design statements stay separate.
- [ ] No stable documentation links to `.scratch` or `.tmp`.

## Comments

Local links and anchors passed. The recipes were checked against current APIs, but not run as standalone examples.
