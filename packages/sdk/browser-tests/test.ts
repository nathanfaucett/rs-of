import { type ChildProcess, spawn } from "node:child_process";
import { dirname, resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { test as base, expect } from "@playwright/test";
import type { PeerApprovals } from "../src/peer-approvals.js";
import type { PeerIdentity } from "../src/peer-identity.js";
import type { DirectSyncSession, DirectSyncStatus } from "../src/peer-session.js";
import type { PeerConnection } from "../src/peer-transport.js";

declare global {
  interface Window {
    identity: PeerIdentity;
    signalingUrl: string;
    approvals: PeerApprovals;
    session: DirectSyncSession;
    syncStatus: DirectSyncStatus | undefined;
    statuses: DirectSyncStatus[];
    watched: DirectSyncStatus[];
    transports: { peer: string; role: PeerConnection["role"]; transport: PeerConnection }[];
    sent: { to: string; type: unknown }[];
    starts: number;
    hold: string | undefined;
    held: (() => void) | undefined;
  }
}

export { expect };

export type Signaling = {
  readonly url: string;
  kill(): Promise<void>;
  restart(): Promise<void>;
};

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");

async function spawnServer(bind: string) {
  const binary = process.env.SIGNALING_SERVER_BIN ?? resolve(root, "target/debug/signaling-server");
  const server: ChildProcess = spawn(binary, [], {
    env: { ...process.env, SIGNAL_BIND: bind },
    stdio: ["ignore", "pipe", "inherit"],
  });
  const stdout = server.stdout;
  if (!stdout) throw new Error("signaling server has no output");
  const line = (await createInterface({ input: stdout })[Symbol.asyncIterator]().next()).value;
  const address = String(line).split(" ").at(-1);
  if (!address) throw new Error("signaling server did not report an address");
  const exited = new Promise<void>((done) => server.once("exit", () => done()));
  return { server, address, exited };
}

export const test = base.extend<{ signaling: Signaling }>({
  signaling: async ({}, use) => {
    const first = await spawnServer("127.0.0.1:0");
    const state: {
      server: ChildProcess;
      address: string;
      exited: Promise<void>;
    } = { ...first };
    try {
      await use({
        get url() {
          return `ws://${state.address}/v1/ws`;
        },
        async kill() {
          const exited = state.exited;
          state.server.kill();
          await exited;
        },
        async restart() {
          const exited = state.exited;
          state.server.kill();
          await exited;
          const next = await spawnServer(state.address);
          state.server = next.server;
          state.address = next.address;
          state.exited = next.exited;
        },
      });
    } finally {
      state.server.kill();
    }
  },
});
