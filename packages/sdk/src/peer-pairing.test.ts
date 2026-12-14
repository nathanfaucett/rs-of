import { expect, it } from "vitest";
import { pairingFragment, parsePairingFragment } from "./peer-pairing.js";

const phrase = "legal winner thank year wave sausage worth useful legal winner thank yellow";
const invitation = {
  roomId: "3f1d9c4e-7a2b-4e58-9c11-2d6f0a8b47e5",
  id: "peer-1",
  publicKey: `ab${"cd".repeat(31)}`,
  phrase,
};

it("round-trips an invitation whose one-time Room is a UUID", () => {
  const fragment = pairingFragment(invitation);
  expect(parsePairingFragment(fragment)).toEqual({ ...invitation, roomId: invitation.roomId });
});

it("rejects an invitation whose Room ID is neither a UUID nor a 64-character key", () => {
  expect(() =>
    parsePairingFragment(pairingFragment({ ...invitation, roomId: "not-a-room" }))
  ).toThrow("Invalid pairing invitation");
  expect(() =>
    parsePairingFragment(pairingFragment({ ...invitation, roomId: "AB".repeat(32) }))
  ).toThrow("Invalid pairing invitation");
});
