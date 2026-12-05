import { spawnSync } from "node:child_process";
import { rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
function run(command, args, env = process.env) {
  const result = spawnSync(command, args, {
    cwd: root,
    env,
    stdio: "inherit",
    timeout: 600000,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}
function requireVersion(command, args, expected) {
  const result = spawnSync(command, args, { encoding: "utf8", timeout: 10000 });
  if (result.status !== 0 || !result.stdout.startsWith(expected)) {
    throw new Error(
      `Build requires ${expected}; got ${result.stdout || result.error || result.stderr}`
    );
  }
}
requireVersion("rustc", ["--version"], "rustc 1.");
requireVersion("wasm-pack", ["--version"], "wasm-pack ");
run(
  "wasm-pack",
  [
    "build",
    "db/wasm",
    "--target",
    "web",
    "--release",
    "--no-opt",
    "--out-dir",
    "../../packages/sql/pkg",
    "--locked",
    "--features",
    "sync",
  ],
  {
    ...process.env,
    CARGO_BUILD_JOBS: process.env.CARGO_BUILD_JOBS ?? "2",
    RUSTFLAGS: "-C link-arg=-zstack-size=16777216",
  }
);
// The root Git ignore covers pkg/. The generated nested ignore would exclude WASM from pnpm pack.
rmSync(new URL("../packages/sql/pkg/.gitignore", import.meta.url), {
  force: true,
});
