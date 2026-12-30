# Management

Use Management to set up a Node and administer an Installation. The browser app uses the IdP, Management, Device, and Storage APIs.

## Open the Dashboard

Install the [development tools and workspace dependencies](../../README.md#development). From the repository root, run:

```sh
pnpm frontend:prepare
```

Follow the [local backend setup](../../README.md#local-backend) to start Unified and the apps. Open the Management URL that Portless prints. Create a disposable Installation, set its first administrator, and sign in. The **Dashboard** opens after setup.

Use **Devices** for Installation Device approval. Use **Storage** for Resource Selection. A Selection requests a Replica on an approved Device. Storage checks Resource access separately. See the [ownership rules](../../docs/architecture.md#identity-device-access-and-selection).

Stop the development processes with Ctrl+C. Keep the same data root and URLs if you want to reopen the Installation.

## Checks

Run these commands from the repository root. Install Playwright Chromium before running the browser check.

```sh
pnpm --filter @ofsdk/management check
pnpm --filter @ofsdk/management test
pnpm --filter @ofsdk/management test:controls
```

The controls suite uses a fixture. For live setup and Device workflows, see the [system test guide](../../tests/system/README.md).
