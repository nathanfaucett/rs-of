import { afterEach, describe, expect, it, vi } from "vitest";
import { NodeSetupRequiredError } from "./browser.js";
import { checkNodeHealth } from "./node-health.js";

const node = "https://node.example.com";
const idp = "https://owner.example.com/identity";
const storage = `${node}/storage`;

afterEach(() => vi.unstubAllGlobals());

function stubFetch(routes: Record<string, number | "error">, state = "ready") {
  const calls: string[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      calls.push(url);
      if (url === `${node}/setup/node`) return Response.json({ state, idp, storage });
      const outcome = routes[url];
      if (outcome === undefined || outcome === "error") throw new Error("connection refused");
      return new Response(null, { status: outcome });
    })
  );
  return calls;
}

describe("checkNodeHealth", () => {
  it("checks the advertised IdP and Storage on a joined Node", async () => {
    const calls = stubFetch({
      [`${idp}/health`]: 200,
      [`${storage}/health`]: 200,
    });
    await expect(checkNodeHealth(node)).resolves.toBeUndefined();
    expect(calls).toEqual([`${node}/setup/node`, `${idp}/health`, `${storage}/health`]);
  });

  it("reports incomplete setup without probing owner services", async () => {
    const calls = stubFetch({}, "awaiting_choice");
    await expect(checkNodeHealth(node)).rejects.toThrow(NodeSetupRequiredError);
    expect(calls).toEqual([`${node}/setup/node`]);
  });

  it.each([
    [{ [`${storage}/health`]: 200 }, "/idp/health: no answer"],
    [{ [`${idp}/health`]: 200, [`${storage}/health`]: 503 }, "/storage/health: status 503"],
    [{}, "/idp/health: no answer, /storage/health: no answer"],
  ])(
    "explains a failed service in plain words and keeps the paths in the cause",
    async (routes, detail) => {
      stubFetch(routes);
      await expect(checkNodeHealth(node)).rejects.toMatchObject({
        message:
          "Your server answered, but sign-in or sync is not available on it. Check that its setup is complete and that it allows this app's address, then try again.",
        cause: new Error(detail),
      });
    }
  );
});
