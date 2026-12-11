import { expect, it } from "vitest";
import { SignalingRoom } from "./index.js";

const room = "ab".repeat(32);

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
