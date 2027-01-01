# Container deployment

Run these examples from the repository root with Docker and Compose. Run one example at a time. Both compositions use loopback port 8080. The separate composition also needs Linux host networking and free loopback ports 3000–3003, 8080 and 8081.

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

Use the [separate composition](../docker-compose.separate.yml) to serve an already provisioned Installation. Supply the matching identity database, encrypted IdP signing database, its deployment secret, and service state together. The Compose file does not provision an Installation. See [configuration samples](../config/README.md#separate-service-state) and [independent setup process tests](../tests/system/README.md#ignored-independent-process-scenarios). The process tests use their own fixtures.

Inject the retained credentials into the Compose invocation through your private environment. Compose requires these values:

- Management uses `MANAGEMENT_IDP_CLIENT_ID` and `MANAGEMENT_IDP_CLIENT_SECRET`.
- Device uses `DEVICE_IDP_CLIENT_ID` and `DEVICE_IDP_CLIENT_SECRET`.
- Storage uses `STORAGE_IDP_OAUTH_CLIENT_ID`, `STORAGE_IDP_OAUTH_CLIENT_SECRET`, `STORAGE_DEVICE_OAUTH_CLIENT_ID`, `STORAGE_DEVICE_OAUTH_CLIENT_SECRET`, and `STORAGE_DEVICE_ENDPOINT_ID`.

Use the same project name that holds the prepared volumes. The following example uses `of-separate-check`:

```sh
docker compose -p of-separate-check -f docker-compose.separate.yml up -d
docker compose -p of-separate-check -f docker-compose.separate.yml ps
curl --fail --retry 20 --retry-delay 1 --retry-all-errors http://127.0.0.1:3000/.well-known/openid-configuration
docker compose -p of-separate-check -f docker-compose.separate.yml down
```

The discovery response must advertise the expected IdP issuer. Check readiness with authenticated requests through each needed service contract before sending user traffic. The separate example advertises loopback HTTP. When you deploy it behind TLS, configure the public service origins, issuer, and audience bindings together. Keep the identity SQL owner on loopback. Use the identity database image from the Compose file for its data. CI also builds the generic `ofdb-sql-server` (port 8081) and `ofdb-kv-server` (port 8080) images. They do not run the domain migrations, so do not use them for `identity.redb`.

The standalone signaling service listens on `127.0.0.1:8080`. Set `HOST` or `PORT` in its environment to change its listener.
