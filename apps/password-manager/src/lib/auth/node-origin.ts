import { createNodeOriginPreference } from "@ofsdk/sdk/node-origin";
import { app } from "$lib/app";

export { normalizeNodeOrigin } from "@ofsdk/sdk/node-origin";

export const { nodeOrigin, loadNodeOrigin, saveNodeOrigin, clearNodeOrigin } =
  createNodeOriginPreference(app.name("node-origin"));
