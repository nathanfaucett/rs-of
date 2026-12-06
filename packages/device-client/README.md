# Device client

Generated TypeScript client for the Installation-level Device authority: Device lifecycle, endpoint trust, pairing, and restrictions. Device ownership, transfer, cleanup, and Device-owned Resource Selection are not part of this API.

Use a complete verified Device API base, including its mount prefix exactly once. Unified mounts this service at `/device`; Management's `/management` API is only for roles, permissions, and assignments.

```ts
import { Configuration, DefaultApi } from "@ofsdk/device-client";

const devices = new DefaultApi(
  new Configuration({
    basePath: "https://node.example/device",
    accessToken: () => currentManagementAudienceToken(),
  }),
);
```

Device administration uses the `idp-management` actor audience and exact Management permissions. The HTTP base is not the OAuth audience. Device approval and Management authorization do not grant Resource access. Storage-owned Resource Selection is pending; native shared-Replica synchronization is not qualified.

Regenerate both client families from `openapi/device.json` with `pnpm openapi:device`. Generated decoding does not authorize an operation or imply that Storage is ready.
