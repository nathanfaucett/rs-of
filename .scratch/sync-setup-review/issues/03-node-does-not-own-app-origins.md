Status: needs-triage
Work status: resolved — implemented on branch `better-sync-ux`

# 03 The Node does not own browser application origins

## User outcome

An operator adds or moves a browser application without restarting the Node in a
refused state, and the Node configuration names only what the Node owns: its
advertised origin and the origin that serves its setup UI.

## Implementation

`APP_ORIGINS` was already not access control — commit 757d7c5f deleted the
origin allowlists. What remained was two leaks:

- the retained Create or Join choice was bound to the configured app origins, so
  adding an application made the Node refuse its own retained state
  (`retained Node choice or HTTPS origins disagree`);
- the app-origin list reached the seeded development fixture, which registered
  browser OAuth redirect URIs.

- `services/unified-server/src/node_setup.rs`: the binding is now the Node's own
  origins (`public_base_url`, `ui_public_uri`) only.
- `services/unified-server/src/serve_config.rs`: `app_origins`, the
  `APP_ORIGINS` environment value, and its validation are deleted.
- `services/unified-server/src/first_run.rs` and `src/cli.rs`: the app-origin
  parameter, the `setup --app-origin` and `seeded --app-origin` flags,
  `BROWSER_APPS`, and `browser_app_origins` are deleted.
- `tests/support/seeded_fixture.rs`: the fixture keeps its own default browser
  application origin (`origin:5174`) for its seeded OAuth client, passes no
  origins to the IdP fixture, and uses the same permissive CORS as the real Node.
  `UnifiedConfig.join_origin` was only CORS input and is deleted with the flag.
- `tests/composition.rs`, `config/unified/config.yaml`, `README.md`, and
  `config/README.md` drop `APP_ORIGINS`.

## Scope and non-goals

- Scope: the unified Node, its seeded development fixture, and its
  documentation.
- Non-goals: the IdP test fixture keeps its own `app_origins` parameter, because
  it seeds a browser OAuth client and its own tests exercise an extra app URL.
  The `join-node` operator tool keeps its own served origin.

## Acceptance checks

- `cargo check -p unified-server --all-targets`
- `cargo check -p unified-server --features test-fixtures --all-targets`
- `cargo test -p unified-server --lib`
- `cargo test -p unified-server --features test-fixtures --test composition -- --test-threads=1`
- `cargo fmt --all -- --check` and `cargo clippy -p unified-server --all-targets -- -D warnings`

## Dependencies

- None.

## Current evidence or qualification limits

- The composition suite passes serially with no app origins.
- The `test-fixtures` build did not compile on the parent commit: `src/cli.rs`
  imported `Ipv4Addr` twice under that feature. The duplicate is removed here,
  because the seeded path needed to compile for the checks above.
