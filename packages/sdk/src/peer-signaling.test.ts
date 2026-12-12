import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { SignalingRoom } from "@ofsdk/signaling-client";
import { expect, it } from "vitest";
import { PeerApprovals } from "./peer-approvals.js";
import { watchApprovedPeers, watchPeerPresence } from "./peer-presence.js";

const { SIGNALING_SERVER_BIN: binary } = process.env;

it.skipIf(!binary)(
  "reports approved Peer presence from the joined Room only",
  async () => {
    const lifetime = new AbortController();
    const server = spawn(binary as string, [], {
      env: { ...process.env, SIGNAL_BIND: "127.0.0.1:0" },
      stdio: ["ignore", "pipe", "inherit"],
    });
    const lines = createInterface({ input: server.stdout });
    try {
      const first = await lines[Symbol.asyncIterator]().next();
      expect(first.value).toMatch(/^listening on 127\.0\.0\.1:\d+$/);
      const url = `ws://${String(first.value).slice("listening on ".length)}/v1/ws`;
      const roomId = "2b".repeat(32);
      const local = "86".repeat(32);
      const remote = "d3".repeat(32);
      const approvals = new PeerApprovals(local, [remote]);
      const changes: string[] = [];
      const unwatch = watchPeerPresence(
        {
          signalingUrl: url,
          roomId,
          identity: { publicKey: local, sign: async () => new Uint8Array(64) },
          approvals,
        },
        (peers) => changes.push(peers[0]?.presence ?? "removed")
      );
      // Presence is unknown until the Room join completes, then absent without the Peer.
      await expect.poll(() => changes.at(-1)).toBe("absent");
      expect(changes.slice(0, 1)).toEqual(["unknown"]);
      const peer = await SignalingRoom.join(url, roomId, { publicKey: remote }, lifetime.signal);
      await expect.poll(() => changes.at(-1)).toBe("recent");
      peer.close();
      await expect.poll(() => changes.at(-1)).toBe("absent");
      const before = changes.length;
      unwatch();
      await approvals.add("ef".repeat(32));
      expect(changes).toHaveLength(before);
    } finally {
      lifetime.abort();
      lines.close();
      server.kill();
    }
  },
  8000
);

it.skipIf(!binary)(
  "watches approved keys across Room presence and socket closure",
  async () => {
    const lifetime = new AbortController();
    const server = spawn(binary as string, [], {
      env: { ...process.env, SIGNAL_BIND: "127.0.0.1:0" },
      stdio: ["ignore", "pipe", "inherit"],
    });
    const lines = createInterface({ input: server.stdout });
    try {
      const first = await lines[Symbol.asyncIterator]().next();
      expect(first.value).toMatch(/^listening on 127\.0\.0\.1:\d+$/);
      const url = `ws://${String(first.value).slice("listening on ".length)}/v1/ws`;
      const roomId = "1a".repeat(32);
      const local = "75".repeat(32);
      const remote = "c2".repeat(32);
      const room = await SignalingRoom.join(url, roomId, { publicKey: local }, lifetime.signal);
      const approvals = new PeerApprovals(local, [remote]);
      const changes: string[] = [];
      const unwatch = watchApprovedPeers(approvals, room, (peers) => {
        changes.push(peers[0]?.presence ?? "removed");
      });
      expect(changes.at(-1)).toBe("absent");
      const peer = await SignalingRoom.join(url, roomId, { publicKey: remote }, lifetime.signal);
      await expect.poll(() => changes.at(-1)).toBe("recent");
      const received = new Promise<unknown>((resolve) => peer.onMessage(resolve));
      room.send(peer.id, { sample: "hello" });
      await expect(received).resolves.toEqual({ from: room.id, payload: { sample: "hello" } });
      peer.close();
      await expect.poll(() => changes.at(-1)).toBe("absent");
      room.close();
      expect(changes.at(-1)).toBe("unknown");
      expect(approvals.list()).toEqual([remote]);
      unwatch();
      await approvals.remove(remote);
      expect(changes.at(-1)).toBe("unknown");
    } finally {
      lifetime.abort();
      lines.close();
      server.kill();
    }
  },
  8000
);
