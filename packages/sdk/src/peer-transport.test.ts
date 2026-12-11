import { expect, it } from "vitest";
import { PeerApprovals } from "./peer-approvals.js";
import { openPeerTransport } from "./peer-transport.js";

it("denies an unapproved opener before signaling", async () => {
  const local = "01".repeat(32),
    peer = "02".repeat(32);
  await expect(
    openPeerTransport({
      room: undefined as never,
      identity: {
        publicKey: local,
        sign: async () => {
          throw Error();
        },
      },
      approvals: new PeerApprovals(local),
      peer,
      scope: { protocol: "test", kind: "sql", store: "a", version: 1 },
    })
  ).rejects.toThrow("Peer is not approved");
});
