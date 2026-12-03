# Define Storage administration grants

Status: needs-triage

## Outcome

Management can administer Storage catalogs without assuming authority to read or write a User's Resource content.

## Acceptance checks

- Define explicit catalog actions and the affected namespaces before adding permissions.
- A Management role grants only the defined operations. A vault remains readable only through its existing namespace and encryption controls.
- Verify permitted and denied operations against the real Storage owner.

Storage data operations currently use User/Application tokens, not Management Roles. This work advances M3 in `docs/goal.md`.
