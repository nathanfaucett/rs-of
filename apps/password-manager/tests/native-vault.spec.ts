import { withNativeVault } from "./native-vault.js";
import { test } from "./sync-node.js";

test("Password Manager opens the selected native Replica without browser access to A Storage", async ({
  browser,
  page,
  request,
  syncNode,
  joinedNode,
}) => {
  await withNativeVault({ browser, page, request, syncNode, joinedNode });
});
