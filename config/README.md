# Server configuration samples

Run commands from the repository root. Relative paths in these samples resolve against the process working directory, not the YAML file. Keep each advertised public base, listener, UI origin, and TLS identity consistent.

The samples describe current server entry points. They do not mean the accepted target architecture is fully implemented. See [target architecture](../docs/architecture.md).

## Independent server samples

| Command           | Default configuration           | Portless public base                    | Direct-run listener | Data directory    |
| ----------------- | ------------------------------- | --------------------------------------- | ------------------- | ----------------- |
| `just idp`        | `config/idp/config.yaml`        | `https://idp.localhost:1355`            | `127.0.0.1:3000`    | `data/idp`        |
| `just management` | `config/management/config.yaml` | `https://management-api.localhost:1355` | `127.0.0.1:3001`    | `data/management` |
| `just device`     | `config/device/config.yaml`     | `https://device.localhost:1355`         | `127.0.0.1:3003`    | `data/device`     |
| `just storage`    | `config/storage/config.yaml`    | `https://storage.localhost:1355`        | `127.0.0.1:3002`    | `data/storage`    |

These recipes run each server through `portless`. Portless terminates HTTPS, assigns a dynamic loopback port through `PORT`, and publishes the public base through `PORTLESS_URL`. `PORT` overrides `server.port` only; `PORTLESS_URL` or `PUBLIC_BASE_URL` override `api_public_uri` (the advertised origin) only. Neither moves the listener off the configured `server.host`; the YAML values are fallbacks for direct `cargo run` without portless. Supply the portless public base URLs to browser or native clients. Independent setup and service operations are defined by the files under `openapi/`.

The current server entry points skip the independent setup ceremony when `PORTLESS_URL` or `PUBLIC_BASE_URL` is set. Run the IdP, Device, and Storage setup flows directly against the configured listener and advertised base, then use the portless recipes for ordinary serving. Current independent Management serves policy APIs and has no separate setup-owner ceremony. These current flows do not make Management the owner of Devices in the target model.

Set `PUBLIC_BASE_URL` to a deployed origin only, with an optional port and no path. A local example is `http://127.0.0.1:3000`; a deployed example is `https://idp.example.com:3444`. The same rule applies to `api_public_uri`, `ui_public_uri`, `setup_ui_origin`, and `oauth2.issuer`, with OAuth issuer exceptions kept in the IdP configuration.

Preserve each server's retained data and TLS/setup state across restart. Do not place passwords, private keys, setup capabilities, or internal record IDs in these samples.

## Separate service state

Management and Device need `SERVER_IDP_OAUTH_CLIENT_ID`, `SERVER_IDP_OAUTH_CLIENT_SECRET`, and `SERVER_IDP_SERVICE_AUDIENCE`. Storage needs `STORAGE_IDP_OAUTH_CLIENT_ID`, `STORAGE_IDP_OAUTH_CLIENT_SECRET`, and `STORAGE_IDP_SERVICE_AUDIENCE`.

The samples in `separate/` set `node`, so the four services keep their data on one [Node](../services/data-node/README.md#accept-services) and need no data directory. The IdP and Device then ask Management for permission decisions. Each needs the ID and secret of its own Client:

- The IdP reads `LIDP_MANAGEMENT_PERMISSIONS__CLIENT_ID` and `LIDP_MANAGEMENT_PERMISSIONS__CLIENT_SECRET`. Its Client authenticates with `client_secret_basic`.
- Device reads `SERVER_MANAGEMENT_PERMISSIONS__CLIENT_ID` and `SERVER_MANAGEMENT_PERMISSIONS__CLIENT_SECRET`. Its Client authenticates with `client_secret_post`.
- Management accepts only the Clients in `SERVER_IDP_PERMISSION_EVALUATOR_CLIENT_ID` and `SERVER_DEVICE_PERMISSION_EVALUATOR_CLIENT_ID`.

Without `node`, Device runs a Node in `node` under its data directory, and Storage also needs `STORAGE_DEVICE_OAUTH_CLIENT_ID`, `STORAGE_DEVICE_OAUTH_CLIENT_SECRET`, `STORAGE_DEVICE_SERVICE_AUDIENCE`, and `STORAGE_DEVICE_ENDPOINT_ID`.

The path in `signing_secret` holds the owner-only deployment secret of the IdP. Keep it off the Node. See [signing key operations](../services/idp-service/docs/design.md#identity-and-issuer-keys) and [container deployment](../docs/deployment.md#separate-services).

## Local composition

`just unified` does not read these YAML files. See [local Node setup](../README.md#local-backend) for the default setup, and [unified-server](../services/unified-server/README.md) for the explicit seeded fixture.

## Alternate configuration

Pass another configuration path before server arguments:

```sh
just device config/device/config.yaml serve --port 3103
```

An explicit listener override must agree with the advertised base and retained TLS identity. Environment overrides do not replace recovery of required retained state.
