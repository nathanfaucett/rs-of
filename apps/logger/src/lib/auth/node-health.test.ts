// @vitest-environment playwright

import { afterEach, describe, expect, it, vi } from "vitest";
import { checkNodeHealth } from "./node-health";

afterEach(() => vi.unstubAllGlobals());

function stubFetch(routes: Record<string, number | "error">) {
  const calls: string[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      calls.push(url);
      const outcome = Object.entries(routes).find(([path]) => url.endsWith(path))?.[1];
      if (outcome === undefined || outcome === "error") throw new Error("connection refused");
      return new Response(null, { status: outcome });
    })
  );
  return calls;
}

describe("checkNodeHealth", () => {
  it("passes when both checkpoints answer", async () => {
    const calls = stubFetch({ "/idp/health": 200, "/storage/health": 200 });
    await expect(checkNodeHealth("https://node.example.com")).resolves.toBeUndefined();
    expect(calls).toEqual([
      "https://node.example.com/idp/health",
      "https://node.example.com/storage/health",
    ]);
  });

  it("rejects when IdP does not answer", async () => {
    stubFetch({ "/idp/health": "error", "/storage/health": 200 });
    await expect(checkNodeHealth("https://node.example.com")).rejects.toThrow(
      /did not answer \/idp\/health/
    );
  });

  it("reports the status when Storage answers with an error", async () => {
    stubFetch({ "/idp/health": 200, "/storage/health": 503 });
    await expect(checkNodeHealth("https://node.example.com")).rejects.toThrow(
      /answered 503 for \/storage\/health/
    );
  });

  it("names both checkpoints when neither is answered", async () => {
    stubFetch({});
    await expect(checkNodeHealth("https://node.example.com")).rejects.toThrow(
      /did not answer \/idp\/health and \/storage\/health/
    );
  });
});
