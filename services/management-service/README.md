# Management policy persistence

Roles, permissions and assignments. See [services/management-server](../management-server/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p management-service --features ofdb --test history
```

The tests check the policy schema and history.

## Reference

Management creates each Role and Permission as one ofdb Logical Row. Its generated ID is the public policy ID. A peer learns policy from history, not by inserting a copy under a retained ID.

Deletion removes the policy row. After a peer learns the deletion, an older copy cannot restore the row. Grants reference policy IDs and do not confer authority when the referenced policy is absent. Reusing a name creates a new ID and does not transfer any grants.

Fresh setup registers the browser OAuth Client under the Management Application (`of:management`). The initial User receives one `admin` Role there. Its explicit Installation grants cover User, Device, Application, OAuth Client, and policy administration, plus `storage.catalog.read` for metadata-only Storage inventory. Setup does not create an IdP Role. Storage data operations still require a token for the owning User and Application namespace.

The setup receipt binds Installation policy to the Management Application ID and commits with the grants. Setup retries do not issue grants again. A delegated grant in another Application does not authorize an Installation action. The Management browser Client can administer OAuth Clients across Applications with the required grant. Management policy endpoints also require `management.policy.administer`, supplied on User token exchange for the Management API audience (`idp-management`).

Completed Installations keep their earlier Client registrations and policy. They are not migrated on restart or setup retry, and removed grants are not restored. The database schema, public routes, and token audience are unchanged. Older incompatible database schemas still require a fresh store.

Management owns the reviewed policy history. Installation security exchanges it through `ManagementHistory` before Device history, with peer admission checked again before apply. The persisted schema and history wire format are unchanged.

See the [management glossary](GLOSSARY.md) for the service terms.
