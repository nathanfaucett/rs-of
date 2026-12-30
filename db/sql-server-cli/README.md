# ofdb-sql-server-cli

Standalone SQL host. See [db/sql](../sql/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo run --locked -p ofdb-sql-server-cli -- --help
```

The command prints host options and exits.

Use the [SQL facade](../sql/README.md) for client and server features. This host serves the database protocol. Use Storage when a workflow needs Resource authorization.
