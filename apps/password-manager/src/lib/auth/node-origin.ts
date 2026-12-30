import { createNodeOriginPreference } from "@ofsdk/sdk/node-origin";

export { normalizeNodeOrigin } from "@ofsdk/sdk/node-origin";

export const { nodeOrigin, loadNodeOrigin, saveNodeOrigin, clearNodeOrigin } =
  createNodeOriginPreference("password-manager:node-origin");
