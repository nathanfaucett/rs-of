import { SignInUnconfirmedError } from "@ofsdk/sdk";
import { StorageOperationError, StorageUnavailableError } from "@ofsdk/storage-client";
import { SyncError } from "@ofsdk/storage-sync-client";

const UNREACHABLE = "Could not reach your server. Check your connection, then try again.";

/** What a server failure means to the User. SDK errors name server parts and status codes. */
function serverMessage(cause: unknown): string | undefined {
  if (cause instanceof StorageUnavailableError) return UNREACHABLE;
  if (cause instanceof SignInUnconfirmedError)
    return "Could not confirm your sign-in. Check your connection, then sign in again.";
  if (cause instanceof SyncError) {
    if (cause.code === "auth")
      return "Your server refused to sync this vault. You can have read-only access, or your access ended. Check your access, then sign in again.";
    if (cause.code === "transport" || cause.code === "unavailable") return UNREACHABLE;
    return undefined;
  }
  if (!(cause instanceof StorageOperationError)) return undefined;
  switch (cause.status) {
    case 401:
      return "Your sign-in ended. Sign in again.";
    case 403:
      return "Your server refused this. Check your access, then sign in again.";
    case 404:
    case 409:
      return "This changed on your server. Reload the page, then try again.";
    default:
      return "Your server could not do this. Try again later.";
  }
}

/** The text of a failed action. Application errors already have text for the User. */
export function errorMessage(cause: unknown, fallback: string): string {
  return (
    serverMessage(cause) ?? (cause instanceof Error && cause.message ? cause.message : fallback)
  );
}

/** The text of a failed exchange. Its other errors are protocol and data details. */
export function syncErrorMessage(cause: unknown): string {
  return (
    serverMessage(cause) ??
    "Could not sync this vault. Check your connection and account access, then sign in again."
  );
}
