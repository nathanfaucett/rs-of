import { discoverNodeServices } from "@ofsdk/sdk";

/**
 * Verifies a Node before the app trusts it for sign-in: both health checkpoints
 * must answer with a success status. This catches an unfinished or down Node
 * before the user is redirected into a broken sign-in flow. A checkpoint that
 * answers with another status reports that status, so an unfinished Node setup
 * is not reported as a Node that does not answer.
 */

const checks = ["/idp/health", "/storage/health"] as const;
const timeoutMs = 5000;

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
  const unanswered = failed.filter((result) => result.status === undefined);
  const failedStatus = failed.filter((result) => result.status !== undefined);
  const parts: string[] = [];
  if (unanswered.length > 0) {
    parts.push(`did not answer ${unanswered.map((result) => result.path).join(" and ")}`);
  }
  for (const result of failedStatus) {
    parts.push(`answered ${result.status} for ${result.path}`);
  }
  if (parts.length === 0) return;
  throw new Error(
    `The Node at ${origin} ${parts.join(" and ")}. ` +
      "Check that the Node is running, that Node setup is complete, and that the Node allows this app's origin."
  );
}
