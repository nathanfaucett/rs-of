import { describe, expect, it } from "vitest";
import {
  composeSignalingUrl,
  splitSignalingUrl,
  suggestedDeviceName,
  unifiedSignalingUrl,
} from "./device-sync";

it.each([
  ["Mozilla/5.0 (X11; Linux x86_64)", 0, "Linux desktop"],
  ["Mozilla/5.0 (Linux; Android 13) Chrome/140 Mobile Safari/537.36", 5, "Android phone"],
  ["Mozilla/5.0 (Linux; Android 13) Chrome/140 Safari/537.36", 5, "Android tablet"],
  ["Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", 5, "iPad"],
  ["Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", 0, "Mac"],
  ["", 0, "Browser device"],
])("suggests a device name for %s with %i touch points", (agent, touchPoints, name) => {
  expect(suggestedDeviceName(agent, touchPoints)).toBe(name);
});

describe("unifiedSignalingUrl", () => {
  it("returns the base URL for configured origins", () => {
    expect(unifiedSignalingUrl("https://unified.localhost:1355")).toBe(
      "wss://unified.localhost:1355/signaling"
    );
    expect(unifiedSignalingUrl("http://unified.localhost:1355")).toBe(
      "ws://unified.localhost:1355/signaling"
    );
  });

  it("suggests nothing without a configured origin", () => {
    expect(unifiedSignalingUrl(undefined)).toBe("");
    expect(unifiedSignalingUrl("")).toBe("");
  });
});

describe("splitSignalingUrl", () => {
  it("splits credentials from the base URL", () => {
    expect(splitSignalingUrl("wss://u:p%40ss@signal.example.com")).toEqual({
      base: "wss://signal.example.com",
      username: "u",
      password: "p@ss",
    });
  });

  it("keeps an invalid path visible without exposing credentials in the URL field", () => {
    expect(splitSignalingUrl("wss://u:p@signal.example.com/v1/ws")).toEqual({
      base: "wss://signal.example.com/v1/ws",
      username: "u",
      password: "p",
    });
  });

  it("passes unusable values through for display", () => {
    expect(splitSignalingUrl("not a url").base).toBe("not a url");
    expect(splitSignalingUrl("wss://signal.example.com/other").base).toBe(
      "wss://signal.example.com/other"
    );
  });
});

describe("composeSignalingUrl", () => {
  it("composes a base URL without credentials", () => {
    expect(composeSignalingUrl("wss://signal.example.com", "", "")).toBe(
      "wss://signal.example.com"
    );
    expect(composeSignalingUrl("wss://signal.example.com/", "", "")).toBe(
      "wss://signal.example.com"
    );
  });

  it("preserves the mount path and percent-encodes credentials", () => {
    expect(composeSignalingUrl("wss://signal.example.com/signaling/", "own er", "p@ss:word")).toBe(
      "wss://own%20er:p%40ss%3Aword@signal.example.com/signaling"
    );
  });

  it("requires both credentials or neither", () => {
    expect(() => composeSignalingUrl("wss://signal.example.com", "owner", "")).toThrow(
      /both a username and a password/
    );
    expect(() => composeSignalingUrl("wss://signal.example.com", "", "secret")).toThrow(
      /both a username and a password/
    );
  });

  it("rejects endpoint URLs, credentials in the URL, and insecure schemes", () => {
    expect(() => composeSignalingUrl("wss://signal.example.com/v1/ws", "", "")).toThrow(
      /Enter a secure signaling URL/
    );
    expect(() => composeSignalingUrl("wss://u:p@signal.example.com", "", "")).toThrow(
      /username and password fields/
    );
    expect(() => composeSignalingUrl("http://signal.example.com", "", "")).toThrow(
      /Enter a secure signaling URL/
    );
    expect(composeSignalingUrl("ws://127.0.0.1:8080", "", "")).toBe("ws://127.0.0.1:8080");
    expect(() => composeSignalingUrl("ws://example.com", "", "")).toThrow(
      /Enter a secure signaling URL/
    );
  });
});
