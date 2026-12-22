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

  it("rejects when IdP does not answer", async () => {
    stubFetch({ [`${idp}/health`]: "error", [`${storage}/health`]: 200 });
    await expect(checkNodeHealth(node)).rejects.toThrow(/did not answer \/idp\/health/);
  });

  it("reports the status when Storage answers with an error", async () => {
    stubFetch({ [`${idp}/health`]: 200, [`${storage}/health`]: 503 });
    await expect(checkNodeHealth(node)).rejects.toThrow(/answered 503 for \/storage\/health/);
  });

  it("names both checkpoints when neither is answered", async () => {
    stubFetch({});
    await expect(checkNodeHealth(node)).rejects.toThrow(
      /did not answer \/idp\/health and \/storage\/health/
    );
  });
});
