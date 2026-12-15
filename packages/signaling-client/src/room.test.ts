import { expect, it } from "vitest";
import { parseSignalingUrl, SignalingRoom } from "./index.js";

const room = "ab".repeat(32);

it("accepts the unified and standalone v1 endpoints", () => {
  expect(parseSignalingUrl("wss://unified.localhost:1355/signaling/v1/ws").pathname).toBe(
    "/signaling/v1/ws"
  );
  expect(parseSignalingUrl("wss://signal.example/v1/ws").pathname).toBe("/v1/ws");
  const protectedUrl = parseSignalingUrl("wss://owner:p%40ss@signal.example/v1/ws");
  expect(protectedUrl.username).toBe("owner");
  expect(protectedUrl.password).toBe("p%40ss");
  expect(() => parseSignalingUrl("wss://owner@signal.example/v1/ws")).toThrow(
    "Invalid signaling URL"
  );
  expect(() => parseSignalingUrl("wss://:secret@signal.example/v1/ws")).toThrow(
    "Invalid signaling URL"
  );
  expect(() => parseSignalingUrl("wss://unified.localhost:1355/signaling/v1/ws?token=x")).toThrow(
    "Invalid signaling URL"
  );
});

it("does not join over non-loopback plain WebSocket or send an invalid Room ID", async () => {
  await expect(SignalingRoom.join("ws://example.test/v1/ws", room)).rejects.toThrow(
    "Invalid signaling URL"
  );
  await expect(SignalingRoom.join("wss://example.test/v1/ws", room.toUpperCase())).rejects.toThrow(
    "Invalid Room ID"
  );
});

it("does not connect after the caller has canceled", async () => {
  await expect(
    SignalingRoom.join("wss://example.test/v1/ws", room, {}, AbortSignal.abort())
  ).rejects.toThrow("Room join canceled");
});
