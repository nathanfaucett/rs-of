# Application administration clarity

Status: ready-for-agent
Work status: resolved

Milestone: M3 — Two-Device offline use and administration

## User outcome

Administrators can distinguish Installation-wide policy from Applications, edit each Role and its Permissions together, and see persisted OAuth Clients after reload.

## Scope

- Clarify Installation-wide Role labels without changing policy ownership or grants.
- Add Role metadata update and move Role Permission editing into an Edit Role dialog.
- Add an authorized, paginated Application Client list and use it in the application detail UI.

## Non-goals

- No Installation Application or Management ownership change.
- No automatic Resource-data access for Installation administrators.
- No migration or backfill of existing policy or Client registrations.
- No Permission definition editor.

## Acceptance checks

- The User Role view labels the nil policy namespace as Installation-wide, not as an Application.
- Each Role has an Edit action for name, description, and assigned Permissions; the separate Role Permissions card is absent.
- A fresh application detail load lists the provisioned operator Client and other persisted Clients authorized for the actor.
- Generated OpenAPI documents and clients match the owning Rust routes.
- Focused Rust, TypeScript, and real-backend browser checks pass.

## Dependencies

Existing IdP Client repository, Management Role repository, OpenAPI generation, and Svelte UI patterns.

## Current evidence

The IdP and Management services own the records. The application now merges authorized persisted Clients with the session-created fallback and edits Role Permissions in the Role dialog. The initial administrator retains every current Installation-scoped identity action. Resource content access remains a separate Storage decision.

Compatibility: the HTTP changes are additive. Existing persisted Roles, grants, Applications, and Clients need no migration. Setup does not backfill grants or create new Clients.

## Comments

Requested from the running application on 2026-11-29.

Implemented and checked on 2026-11-29. Focused Rust, Svelte, TypeScript, OpenAPI, and four seeded real-backend browser scenarios pass, including a 101-Client list and independent Role save permissions. The fresh Create scenario passed the new administration assertions, then failed the unrelated interrupted-merge assertion at `e2e/create-installation.e2e.ts:1888`. The full OpenAPI qualification timed out during its final service-test stage; its completed generation/check stages and the same final filtered OpenAPI tests pass separately. Whole-tree lint passes. Whole-tree type checking remains blocked by existing SQL generated-API errors at `packages/sql/src/database.ts:151` and `:156`. Feature-powerset and CRAP checks were not run.
