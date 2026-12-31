import { expect, it } from "vitest";
import { PeerApprovals } from "./peer-approvals.js";
import { startDirectSyncSession } from "./peer-session.js";

const identity = {
  publicKey: "01".repeat(32),
  sign: async () => new Uint8Array(64),
};
const base = {
  signalingUrl: "ws://127.0.0.1:9",
  roomId: "12".repeat(32),
  identity,
  approvals: new PeerApprovals(identity.publicKey),
  channels: [
    {
      scope: { protocol: "demo", kind: "sql", store: "12".repeat(32), version: 1 },
      onTransport: () => {},
    },
  ],
};

it("rejects invalid session input before any network use", () => {
  expect(() => startDirectSyncSession({ ...base, signalingUrl: "http://127.0.0.1/v1/ws" })).toThrow(
    "Invalid signaling URL"
  );
  expect(() => startDirectSyncSession({ ...base, roomId: "room" })).toThrow("Invalid Room ID");
  expect(() =>
    startDirectSyncSession({
      ...base,
      channels: [
        { scope: { protocol: "", kind: "sql", store: "s", version: 1 }, onTransport: () => {} },
      ],
    })
  ).toThrow("Invalid direct-sync scope");
  expect(() =>
    startDirectSyncSession({ ...base, stunServers: ["turn:relay.example:3478"] })
  ).toThrow("Invalid STUN server URL");
  expect(() => startDirectSyncSession({ ...base, reconnect: { maxDelayMs: 1 } })).toThrow(
    "Invalid reconnect delays"
  );
});

it("stops a session that never joined and reports the stopped status", () => {
  const session = startDirectSyncSession(base);
  session.stop();
  const seen: string[] = [];
  const unwatch = session.watch((status) => seen.push(status.state));
  expect(seen).toEqual(["stopped"]);
  unwatch();
  session.stop();
  expect(seen).toEqual(["stopped"]);
});

it("reports the signaling server as unreachable when the Room join fails", async () => {
  // Nothing answers on the discard port, so the first join fails at once.
  const session = startDirectSyncSession(base);
  const seen: string[] = [];
  const unwatch = session.watch((status) => seen.push(status.signaling));
  const deadline = Date.now() + 5000;
  while (session.status.signaling !== "unreachable" && Date.now() < deadline) {
    await new Promise((done) => setTimeout(done, 20));
  }
  unwatch();
  const reported = session.status.signaling;
  session.stop();
  expect(reported).toBe("unreachable");
  expect(seen).toContain("connecting");
});
