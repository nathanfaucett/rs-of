// @vitest-environment playwright

import { beforeEach, describe, expect, it } from "vitest";
import { clearNodeOrigin, loadNodeOrigin, nodeOrigin, saveNodeOrigin } from "./node-origin";

beforeEach(() => {
  localStorage.clear();
});

describe("normalizeNodeOrigin behavior through saveNodeOrigin", () => {
  it("keeps https origins and strips a trailing slash", () => {
    expect(saveNodeOrigin("https://node.example.com/")).toBe("https://node.example.com");
  });

  it("keeps ports and accepts http only for loopback", () => {
    expect(saveNodeOrigin("http://127.0.0.1:1355")).toBe("http://127.0.0.1:1355");
    expect(() => saveNodeOrigin("http://node.example.com")).toThrow(/https/i);
  });

  it("rejects paths, credentials, and non-URLs", () => {
    expect(() => saveNodeOrigin("https://node.example.com/setup")).toThrow(/without a path/);
    expect(() => saveNodeOrigin("https://user:pass@node.example.com")).toThrow(/credentials/);
    expect(() => saveNodeOrigin("not a url")).toThrow(/valid Node URL/);
  });
});

describe("stored override", () => {
  it("round-trips through storage and falls back after a clear", () => {
    expect(nodeOrigin(undefined)).toBe("https://unified.localhost:1355");
    saveNodeOrigin("https://node.example.com");
    expect(nodeOrigin(undefined)).toBe("https://node.example.com");
    expect(nodeOrigin("https://env.example.com")).toBe("https://node.example.com");
    clearNodeOrigin();
    expect(nodeOrigin("https://env.example.com")).toBe("https://env.example.com");
  });

  it("ignores a stored value that no longer validates", () => {
    localStorage.setItem("logger:node-origin", "not a url");
    expect(loadNodeOrigin()).toBeUndefined();
    expect(localStorage.getItem("logger:node-origin")).toBeNull();
  });
});
