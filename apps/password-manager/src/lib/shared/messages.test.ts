import { SignInUnconfirmedError } from "@ofsdk/sdk";
import { DatabaseOperationError, StorageUnavailableError } from "@ofsdk/storage-client";
import { SyncError } from "@ofsdk/storage-sync-client";
import { expect, it } from "vitest";
import { errorMessage, syncErrorMessage } from "./messages";

const unreachable = "Could not reach your server. Check your connection, then try again.";

it.each([
  [new DatabaseOperationError(401), "Your sign-in ended. Sign in again."],
  [
    new DatabaseOperationError(403),
    "Your server refused this. Check your access, then sign in again.",
  ],
  [
    new DatabaseOperationError(404),
    "This changed on your server. Reload the page, then try again.",
  ],
  [new DatabaseOperationError(503), "Your server could not do this. Try again later."],
  [
    new StorageUnavailableError("Storage service is unavailable. Check the Node status"),
    unreachable,
  ],
  [
    new SignInUnconfirmedError(new TypeError("Failed to fetch")),
    "Could not confirm your sign-in. Check your connection, then sign in again.",
  ],
  [new Error("This is your own sharing ID."), "This is your own sharing ID."],
  ["unknown", "Try again."],
])("explains a failed action without server terms: %s", (cause, text) => {
  expect(errorMessage(cause, "Try again.")).toBe(text);
});

it("explains a failed exchange without protocol details", () => {
  expect(syncErrorMessage(new SyncError("transport", "Sync WebSocket closed"))).toBe(unreachable);
  for (const cause of [
    new SyncError("protocol", "Invalid sync session message"),
    new Error("The replica must contain exactly the bound vault."),
  ])
    expect(syncErrorMessage(cause)).toMatch(
      /^Could not sync this vault\. .* then sign in again\.$/
    );
});
