import { discoverNodeServices } from "./browser.js";

const checks = ["/idp/health", "/storage/health"] as const;
const timeoutMs = 5000;

/** Check the IdP and Storage advertised by the Node, not listener liveness. */
export async function checkNodeHealth(origin: string): Promise<void> {
  const { idp, storage } = await discoverNodeServices(origin);
  const bases = [idp, storage];
  const results = await Promise.all(
    checks.map(async (path, index) => {
      try {
        const response = await fetch(`${bases[index]}/health`, {
          cache: "no-store",
          credentials: "omit",
          redirect: "error",
          signal: AbortSignal.timeout(timeoutMs),
        });
        return { path, ok: response.ok, status: response.status };
      } catch {
        return { path, ok: false, status: undefined };
      }
    })
  );
  const failed = results.filter((result) => !result.ok);
  if (failed.length === 0) return;
  // The paths help an operator. The message is for the person who uses the app.
  throw new Error(
    "Your server answered, but sign-in or sync is not available on it. " +
      "Check that its setup is complete and that it allows this app's address, then try again.",
    {
      cause: new Error(
        failed
          .map(
            ({ path, status }) =>
              `${path}: ${status === undefined ? "no answer" : `status ${status}`}`
          )
          .join(", ")
      ),
    }
  );
}
