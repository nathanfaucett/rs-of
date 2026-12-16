/**
 * Verifies a Node before the app trusts it for sign-in: both health checkpoints
 * must answer with a success status. This catches an unfinished or down Node
 * before the user is redirected into a broken sign-in flow.
 */

const checks = ["/idp/health", "/storage/health"] as const;
const timeoutMs = 5000;

export async function checkNodeHealth(origin: string): Promise<void> {
  const results = await Promise.all(
    checks.map(async (path) => {
      try {
        const response = await fetch(`${origin}${path}`, {
          cache: "no-store",
          credentials: "omit",
          redirect: "error",
          signal: AbortSignal.timeout(timeoutMs),
        });
        return { path, ok: response.ok };
      } catch {
        return { path, ok: false };
      }
    })
  );
  const failed = results.filter((result) => !result.ok).map((result) => result.path);
  if (failed.length > 0) {
    throw new Error(
      `The Node at ${origin} did not answer ${failed.join(" and ")}. ` +
        "Check that the Node is running, that Node setup is complete, and that the Node allows this app's origin."
    );
  }
}
