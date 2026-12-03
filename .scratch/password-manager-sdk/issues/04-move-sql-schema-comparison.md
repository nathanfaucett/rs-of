# 04: Validate vault schemas through the SQL facade

Status: ready-for-agent

Work status: resolved

**What to build:** Password Manager declares its expected schema and validates vault-specific records. `@ofsdk/sql` compares schemas without exposing engine catalog queries or normalization to the app.

**Blocked by:** None (can start immediately).

- [x] Replace the app's catalog queries and comparison in the same change that adds or reuses the SQL facade operation. Do not retain a second implementation.
- [x] Equivalent schemas pass; incompatible schemas fail before the app accepts the database. Encrypted envelope and vault record checks remain app-owned.
- [x] A valid existing vault opens and unlocks; invalid history is rejected without destructive writes. No vault format change, migration, or schema version path.
- [x] Verify through the SQL facade and the existing vault open and validation tests.

## Comments

The SQL facade Chromium test and both vault startup tests passed.
