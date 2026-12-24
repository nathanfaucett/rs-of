import { expect, it } from "vitest";
import { pairingQuery, parsePairingQuery } from "./peer-pairing.js";

const invitation = {
  roomId: "3f1d9c4e-7a2b-4e58-9c11-2d6f0a8b47e5",
  id: "peer-1",
  publicKey: `ab${"cd".repeat(31)}`,
  signalingUrl: "wss://device:p%40ss%26word@node.example.com/signaling",
};

it("round-trips an invitation whose one-time Room is a UUID", () => {
  const url = new URL("https://app.example.com/settings");
  url.search = pairingQuery(invitation).toString();
  expect(url.hash).toBe("");
  expect(parsePairingQuery(new URL(url.href).searchParams)).toEqual(invitation);
});

it("rejects missing or invalid signaling URLs", () => {
  const query = pairingQuery(invitation);
  query.delete("signaling");
  expect(() => parsePairingQuery(query)).toThrow();
  expect(() =>
    parsePairingQuery(
      pairingQuery({
        ...invitation,
        signalingUrl: "ws://signal.example.com",
      })
    )
  ).toThrow("Invalid signaling URL");
});

it("rejects an invitation whose Room ID is neither a UUID nor a 64-character key", () => {
  expect(() => parsePairingQuery(pairingQuery({ ...invitation, roomId: "not-a-room" }))).toThrow(
    "Invalid pairing invitation"
  );
  expect(() => parsePairingQuery(pairingQuery({ ...invitation, roomId: "AB".repeat(32) }))).toThrow(
    "Invalid pairing invitation"
  );
});

it("rejects ambiguous invitation parameters", () => {
  const query = pairingQuery(invitation);
  query.append("signaling", invitation.signalingUrl);
  expect(() => parsePairingQuery(query)).toThrow("Invalid pairing invitation");
});
