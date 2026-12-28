import { execFileSync } from "node:child_process";
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";

const consumer = "artifacts/consumer";
const run = (command, args, cwd = ".") =>
  execFileSync(command, args, { cwd, stdio: "inherit", timeout: 60_000 });
await rm(consumer, { recursive: true, force: true });
await mkdir(consumer, { recursive: true });
run("pnpm", ["pack", "--out", "artifacts/kv.tgz"]);
await writeFile(`${consumer}/package.json`, JSON.stringify({ private: true, type: "module" }));
run(
  "npm",
  [
    "install",
    "../kv.tgz",
    "--offline",
    "--ignore-scripts",
    "--no-package-lock",
    "--no-audit",
    "--no-fund",
  ],
  consumer
);
const installed = JSON.parse(
  await readFile(`${consumer}/node_modules/@ofsdk/kv/package.json`, "utf8")
);
for (const [name, entry] of [
  ["esm", "."],
  ["browser", "./browser"],
]) {
  const module = installed.exports[entry].default.slice(2);
  await writeFile(
    `${consumer}/${name}.js`,
    `export * from "./node_modules/@ofsdk/kv/${module}";\n`
  );
}
const readme = await readFile("README.md", "utf8");
const notificationExample = readme
  .split("## Local change notifications")[1]
  .match(/```ts\n([\s\S]*?)```/)?.[1];
if (!notificationExample) throw new Error("Missing KV notification example");
await writeFile(`${consumer}/notification.ts`, notificationExample);
await writeFile(
  `${consumer}/check.ts`,
  `
import { CommitError, Database, type KvValue, type SyncRole, type SyncTransport } from "@ofsdk/kv";
import { CommitError as BrowserCommitError, Database as BrowserDatabase, type KvValue as BrowserKvValue } from "@ofsdk/kv/browser";
declare const transport: SyncTransport;
const role: SyncRole = "initiator";
const value: KvValue & BrowserKvValue = { values: [1, true, null] };
for (const Entry of [Database, BrowserDatabase]) {
  const database = await Entry.open("consumer");
  const client = database.client().withDeadline(1000n);
  const tx = await client.transaction();
  try {
    await tx.set("key", value);
    await tx.commit();
  } catch (error) {
    if (error instanceof CommitError || error instanceof BrowserCommitError) {
      const outcome: "unknown" = error.outcome;
      console.log(outcome, await client.get("key"));
    }
    throw error;
  } finally {
    tx.close();
    client.close();
  }
  await database.synchronizeHistory(transport, role);
}
`
);
run("pnpm", [
  "exec",
  "tsc",
  "--noEmit",
  "--strict",
  "--target",
  "ES2022",
  "--module",
  "ESNext",
  "--moduleResolution",
  "bundler",
  "--lib",
  "ES2022,DOM,ESNext.Disposable",
  `${consumer}/check.ts`,
  `${consumer}/notification.ts`,
]);
