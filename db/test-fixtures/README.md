# Test fixtures

These certificates and private keys are test-only. They are self-contained fixtures for TLS and mTLS tests. Never use them in a deployed service or trust them outside the test suite.

The [SQL client CLI](../sql-client-cli/README.md) integration tests use these files on loopback. From the repository root, use the repository Rust toolchain to run:

```sh
cargo test --locked -p ofdb-sql-client-cli --features in-memory,remote --test cli remote_cli_verifies_tls_with_the_configured_ca
```

The test connects over loopback TLS with the fixture CA and runs one SQL statement.
