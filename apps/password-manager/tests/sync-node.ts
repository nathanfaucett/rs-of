import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import { resolve } from "node:path";
import { test as base, expect } from "@playwright/test";
import { managementOrigin, nodeOrigin, nodePort, repositoryRoot } from "./sync-test-config.js";

interface SyncNode {
  dataRoot: string;
  start(expectedState: "awaiting_choice" | "ready"): Promise<void>;
  stop(): Promise<void>;
}

export const test = base.extend<{ syncNode: SyncNode }>({
  syncNode: async ({ request }, use) => {
    const temp = resolve(repositoryRoot, ".tmp");
    await mkdir(temp, { recursive: true });
    const dataRoot = await mkdtemp(resolve(temp, "vault-sync-node-"));
    const portless = resolve(repositoryRoot, "node_modules/.bin/portless");
    const hostname = new URL(nodeOrigin).hostname;
    const { CARGO_TARGET_DIR, PORTLESS_PORT } = process.env;
    const target = CARGO_TARGET_DIR ? resolve(CARGO_TARGET_DIR) : resolve(repositoryRoot, "target");
    const env = { ...process.env, PORTLESS_PORT: PORTLESS_PORT ?? "1355" };
    const alias = (...args: string[]) =>
      execFileSync(portless, ["alias", ...args], { cwd: repositoryRoot, env });
    let child: ChildProcess | undefined;
    const node: SyncNode = {
      dataRoot,
      async start(expectedState) {
        if (child) throw new Error("Stop the Unified Node before starting it again");
        child = spawn(
          resolve(target, "debug/unified-server"),
          [
            "serve",
            "--data-dir",
            dataRoot,
            "--origin",
            managementOrigin,
            "--port",
            String(nodePort),
          ],
          { cwd: repositoryRoot, env: { ...env, PORTLESS_URL: nodeOrigin }, stdio: "inherit" }
        );
        const running = child;
        await once(running, "spawn");
        await expect
          .poll(
            async () => {
              if (running.exitCode !== null || running.signalCode !== null) {
                throw new Error(
                  `Unified Node exited during startup: ${running.exitCode ?? running.signalCode}`
                );
              }
              const response = await request
                .get(`${nodeOrigin}/setup/node`, { timeout: 2_000 })
                .catch(() => null);
              if (!response) return undefined;
              try {
                return response.ok() ? (await response.json()).state : undefined;
              } finally {
                await response.dispose();
              }
            },
            {
              timeout: 120_000,
              message: `The production Unified Node did not reach ${expectedState}`,
            }
          )
          .toBe(expectedState);
      },
      async stop() {
        const running = child;
        child = undefined;
        if (!running?.pid || running.exitCode !== null || running.signalCode !== null) return;
        const exited = once(running, "exit");
        const timeout = setTimeout(() => running.kill("SIGKILL"), 15_000);
        try {
          running.kill("SIGTERM");
          const [code, signal] = await exited;
          expect({ code, signal }, "Unified Node must shut down cleanly").toEqual({
            code: 0,
            signal: null,
          });
        } finally {
          clearTimeout(timeout);
        }
      },
    };

    let registered = false;
    try {
      alias(hostname, String(nodePort));
      registered = true;
      await node.start("awaiting_choice");
      await use(node);
    } finally {
      try {
        await node.stop();
      } finally {
        try {
          if (registered) alias("--remove", hostname);
        } finally {
          await rm(dataRoot, { recursive: true, force: true });
        }
      }
    }
  },
});
