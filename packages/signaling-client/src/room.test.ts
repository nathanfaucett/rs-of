import { expect, it } from "vitest";
import { checkSignalingUrl, parseSignalingUrl, SignalingRoom } from "./index.js";

const room = "ab".repeat(32);

it("accepts a base URL and appends the well-known path", () => {
  expect(parseSignalingUrl("wss://unified.localhost:1355/signaling/").href).toBe(
    "wss://unified.localhost:1355/signaling/v1/ws"
  );
  expect(parseSignalingUrl("wss://signal.example/").href).toBe("wss://signal.example/v1/ws");
  const protectedUrl = parseSignalingUrl("wss://owner:p%40ss@signal.example");
  expect(protectedUrl.href).toBe("wss://owner:p%40ss@signal.example/v1/ws");
  expect(protectedUrl.username).toBe("owner");
  expect(protectedUrl.password).toBe("p%40ss");
  expect(() => parseSignalingUrl("wss://owner@signal.example")).toThrow("Invalid signaling URL");
  expect(() => parseSignalingUrl("wss://:secret@signal.example")).toThrow("Invalid signaling URL");
  expect(() => parseSignalingUrl("wss://signal.example/v1/ws")).toThrow("Invalid signaling URL");
  expect(() => parseSignalingUrl("wss://unified.localhost:1355/signaling/v1/ws")).toThrow(
    "Invalid signaling URL"
  );
  expect(() => parseSignalingUrl("wss://signal.example/?token=x")).toThrow("Invalid signaling URL");
});

it("rejects a signaling check without a server", async () => {
  await expect(checkSignalingUrl("wss://127.0.0.1:1", 250)).rejects.toThrow();
  await expect(checkSignalingUrl("not a url")).rejects.toThrow("Invalid signaling URL");
});

it("does not join over non-loopback plain WebSocket or send an invalid Room ID", async () => {
  await expect(SignalingRoom.join("ws://example.test", room)).rejects.toThrow(
    "Invalid signaling URL"
  );
  await expect(SignalingRoom.join("wss://example.test", room.toUpperCase())).rejects.toThrow(
    "Invalid Room ID"
  );
});

it("does not connect after the caller has canceled", async () => {
  await expect(
    SignalingRoom.join("wss://example.test", room, {}, AbortSignal.abort())
  ).rejects.toThrow("Room join canceled");
});
