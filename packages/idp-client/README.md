# IdP Client

Generated from the canonical `openapi/idp.json` contract using OpenAPI Generator 7.25.0. The owner package exports normal IdP operations and the tagged `OwnerSetupApi` module. Setup is owner-local at `/setup/owner/...` relative to each configured owner base in both deployment layouts; no aggregate SetupApi or route alias remains.

Use the built workspace package from this checkout.

## Check the service

Build from the repository root with `pnpm --filter @ofsdk/idp-client build`. Start a [local Installation](../../README.md#local-backend). In a TypeScript workspace consumer, run this against the Unified URL that Portless prints. Replace the URL if it differs.

```ts
import { Configuration, DefaultApi } from "@ofsdk/idp-client";

const api = new DefaultApi(
  new Configuration({ basePath: "https://unified.localhost:1355/idp" })
);
const health = await api.healthRaw();
console.log(health.raw.status); // 200 when the service is healthy
```

This one-shot request leaves no client connection open. For authorized operations, configure the access token for the selected owner operation. See [OpenAPI](../../openapi/idp.json). Run `pnpm --filter @ofsdk/idp-client check` and `test` from the repository root.

Configure a complete verified HTTPS **IdP owner base**, including its mount prefix once. Send transient `Setup <code>` only to the intended setup operation; omit cookies, reject redirects and disable caching. Admission is not OAuth authorization. A 202 response accepts work, not completion; cancellation 204 signals cancellation, not finished cleanup.

From the repository root, export with `pnpm openapi:export` and generate with `pnpm openapi`. CI builds the SDKs and rejects generated drift. Never hand-edit derived contracts or SDKs; run generation serially.
