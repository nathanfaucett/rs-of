import { execFileSync } from "node:child_process";
import { readdirSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

// Turborepo never evicts local cache entries. CI saves the cache after each run, so it would only grow.
const root = fileURLToPath(new URL("..", import.meta.url));
const cache = `${root}.turbo/cache`;
const plan = JSON.parse(
  execFileSync("pnpm", ["exec", "turbo", "run", "build", "--filter=./packages/*", "--dry=json"], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  })
);
const used = plan.tasks.map((task) => task.hash);
if (used.length === 0) throw new Error("Turborepo reported no build tasks");
for (const entry of readdirSync(cache)) {
  if (!used.some((hash) => entry.startsWith(hash)))
    rmSync(`${cache}/${entry}`, { recursive: true });
}
