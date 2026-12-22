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

The current server entry points skip the independent setup ceremony when `PORTLESS_URL` or `PUBLIC_BASE_URL` is set. Run the IdP, Device, and Storage setup flows directly against the configured listener and advertised base, then use the portless recipes for ordinary serving. Current independent Management serves policy APIs and has no separate setup-owner ceremony. These current flows do not make Management the owner of Device records in the target model.

Set `PUBLIC_BASE_URL` to a deployed origin only, with an optional port and no path. A local example is `http://127.0.0.1:3000`; a deployed example is `https://idp.example.com:3444`. The same rule applies to `api_public_uri`, `ui_public_uri`, `setup_ui_origin`, and `oauth2.issuer`, with OAuth issuer exceptions kept in the IdP configuration.

Preserve each server's retained data and TLS/setup state across restart. Do not place passwords, private keys, setup capabilities, or internal record IDs in these samples.

## Container images

The independent server images contain only the binary and runtime dependencies. Configurations are provided at compose startup via mounted volumes or environment variables. `PUBLIC_BASE_URL`/`UI_PUBLIC_URI` override the advertised origin (`api_public_uri`); `PORT` overrides `server.port`. The IdP image sets `local_private_keys: true` by default: issuer keys live in `/app/data/idp-keys.redb` so the image boots without a platform credential store. Remove the flag to use the OS credential store instead. The storage image also expects `STORAGE_IDP_OAUTH_CLIENT_ID`, `STORAGE_IDP_OAUTH_CLIENT_SECRET`, and `STORAGE_IDP_SERVICE_AUDIENCE` (see `storage.yaml`); a fresh `/app/data` volume must contain `data/replicas`. The management image requires `SERVER_IDP_OAUTH_CLIENT_ID`, `SERVER_IDP_OAUTH_CLIENT_SECRET`, and `SERVER_IDP_SERVICE_AUDIENCE`. For `config/unified/config.yaml`, set `PUBLIC_BASE_URL` to the Node API HTTPS URL. If it has a path, strip that prefix at the TLS proxy. `UI_PUBLIC_URI` overrides the default GitHub Pages Management app URL. The signaling image listens on `0.0.0.0:8080`; set `PORT` to change the port, or `SIGNAL_BIND=host:port` for full control. No image uses Portless.

See the compose examples in [README](../README.md#compose-examples): `docker-compose.separate.yml` runs these independent services with two domain-aware SQL owners, and `docker-compose.unified.yml` runs one unified Node. The Node binds its retained Create or Join choice to its own origins only; it never records where a browser application is served.

## Local composition

`just unified` does not read these YAML files. See [local Node setup](../README.md#local-backend) for the default Create and Join flows, and [unified-server](../services/unified-server/README.md) for the explicit seeded fixture.

## Alternate configuration

Pass another configuration path before server arguments:

```sh
just device config/device/config.yaml serve --port 3103
```

An explicit listener override must agree with the advertised base and retained TLS identity. Environment overrides do not replace recovery of required retained state.
