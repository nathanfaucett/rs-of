# Container deployment

Run these examples from the repository root with Docker and Compose. Run one example at a time. Both compositions use loopback port 8080. The separate composition also needs Linux host networking and free loopback ports 3000–3003, 7443 and 8080.

The images serve HTTP. Put a TLS proxy in front of the public APIs for browser use. Set the advertised URLs to those that clients can reach. Keep the data volumes and public URLs across restarts. The browser apps run separately.

CI builds the image targets in the [Dockerfile](../Dockerfile). Main builds can publish `main` and `sha-<commit>` tags under `ghcr.io/nathanfaucett/rs-of/`. These tags can be available before tests finish. If a pull returns `denied`, an expired login can be the cause; run `docker logout ghcr.io` and try again. If you still cannot pull the images, build the relevant Compose services with `docker compose -f <file> build`. To run locally built images, add `--pull never` to Compose `up`.

## One Unified container

The image has no built-in configuration, so mount one. For a listener check, use a new container and volume name. Replace the example HTTPS URL with your proxy URL before using browser setup.

```sh
docker run --rm -d --name of-unified-check \
  -p 127.0.0.1:8080:8080 \
  -e PUBLIC_BASE_URL=https://node.example.com \
  -v "$PWD/config/unified/config.yaml:/app/config.yaml:ro" \
  -v of-unified-check-data:/app/data \
  ghcr.io/nathanfaucett/rs-of/unified-server:main
curl --fail --retry 20 --retry-delay 1 --retry-all-errors http://127.0.0.1:8080/health
docker stop of-unified-check
docker volume rm of-unified-check-data
```

The probe returns `200 OK` with `ok` once the listener starts. Remove only the test volume you created.

## Unified composition

Set `PUBLIC_BASE_URL` to the Node API HTTPS URL. If the URL has a path, set the TLS proxy to strip it before forwarding. Set `UI_PUBLIC_URI` to your Management app HTTPS URL if you use your own build. The default is the project's GitHub Pages Management URL. Keep both URLs free of credentials, queries, and fragments.

```sh
docker compose -p of-unified-check -f docker-compose.unified.yml up -d
curl --fail --retry 20 --retry-delay 1 --retry-all-errors http://127.0.0.1:8080/health
curl --fail --retry 20 --retry-delay 1 --retry-all-errors http://127.0.0.1:8080/setup/node
docker compose -p of-unified-check -f docker-compose.unified.yml down
```

Use the [Node descriptor](../openapi/node.json) to check setup status. Listener health can return 200 before the Installation is ready, and `/setup/node` returns 503 while the setup runtime starts. Unified service health handlers under `/idp/health`, `/management/health`, `/device/health`, and `/storage/health` return 503 while their service is stopped. See [Unified setup](../services/unified-server/README.md#set-up-and-restart) and [peer signaling](../services/unified-server/README.md#peer-signaling).

To let other Nodes reach a server in a container, publish the UDP port of its Node. Set that port as `bind` in `network.json` under the `node` directory of the data volume. An invitation contains only the addresses that the container sees. See the [data Node network settings](../services/data-node/README.md#network-settings).

For a disposable project, add `--volumes` to `down` after the probe to remove its data.

## Separate services

The [separate composition](../docker-compose.separate.yml) runs the four services and one Node that holds all their data. Only the Node has a volume. You can replace a service container without losing data.

Prepare these before the first start:

1. An Installation that was set up without a Node. The Compose file does not provision one.
2. A certificate directory. Put `ca.pem`, `node.pem`, `node.key` and the certificates `idp.pem`, `management.pem`, `device.pem` and `storage.pem` in `node/`. The Node certificate must be valid for `localhost`. Put `ca.pem`, `client.pem` and `client.key` of each service in `idp/`, `management/`, `device/` and `storage/`.
3. A directory with the retained `idp-signing.secret`. Only the IdP container mounts it. Never put it in the Node volume.
4. The Node volume with the Installation data. See [the files to copy](../services/data-node/README.md#accept-services). For a volume without a Node key, create one with `docker compose -p of-separate-check -f docker-compose.separate.yml run --rm node identity /app/data`.

The containers run as user 65532, which must own the private files.

Supply these values through your private environment:

- `OF_CERTIFICATES` and `IDP_SECRETS` are the two directories.
- The IdP and Device each need a Client that may ask Management for permission decisions: `IDP_PERMISSION_EVALUATOR_CLIENT_ID`, `IDP_PERMISSION_EVALUATOR_CLIENT_SECRET`, `DEVICE_PERMISSION_EVALUATOR_CLIENT_ID` and `DEVICE_PERMISSION_EVALUATOR_CLIENT_SECRET`.
- Management uses `MANAGEMENT_IDP_CLIENT_ID` and `MANAGEMENT_IDP_CLIENT_SECRET`.
- Device uses `DEVICE_IDP_CLIENT_ID` and `DEVICE_IDP_CLIENT_SECRET`.
- Storage uses `STORAGE_IDP_OAUTH_CLIENT_ID` and `STORAGE_IDP_OAUTH_CLIENT_SECRET`.

Use the same project name that holds the prepared volume. The following example uses `of-separate-check`:

```sh
docker compose -p of-separate-check -f docker-compose.separate.yml up -d
docker compose -p of-separate-check -f docker-compose.separate.yml ps
curl --fail --retry 20 --retry-delay 1 --retry-all-errors http://127.0.0.1:3000/.well-known/openid-configuration
docker compose -p of-separate-check -f docker-compose.separate.yml down
```

The discovery response must advertise the expected IdP issuer. A `/health` response shows only that the service runs. It does not check the Node. Check readiness with authenticated requests through each needed service contract before sending user traffic. The separate example advertises loopback HTTP. When you deploy it behind TLS, configure the public service origins, issuer, and audience bindings together.

Separate services do not serve `/setup/node`, so the browser apps cannot discover them from one Node URL. Build the apps with the [fixed-client settings](../apps/password-manager/README.md), or let your proxy answer `/setup/node` with the [Node descriptor](../openapi/node.json). If the proxy routes by path and keeps the path, set `server.prefix` of each service to its path, for example `/storage`. The Storage API always has the path `/storage`. The other services have no path by default.

To use another Node, follow [Move the services to another Node](../services/data-node/README.md#move-the-services-to-another-node). The `endpoint` is in the four files under `config/separate`.

CI also builds the generic `ofdb-sql-server` (port 8081) and `ofdb-kv-server` (port 8080) images. The services do not use them.

The standalone signaling service listens on `127.0.0.1:8080`. Set `HOST` or `PORT` in its environment to change its listener.
