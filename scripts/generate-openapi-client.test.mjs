import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";

const root = path.resolve(import.meta.dirname, "..");
const realPnpm = spawnSync("which", ["pnpm"], {
  encoding: "utf8",
}).stdout.trim();
const currentStorageArtifacts = [
  "packages/storage-client/src/generated",
  "services/storage-api-client",
  "services/model/src/http/storage_api",
];
const legacyStorageArtifacts = ["services/model/src/http/storage", "services/storage-client"];
function digest(directories) {
  const hash = createHash("sha256");
  function visit(dir) {
    for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
      a.name.localeCompare(b.name)
    )) {
      if (entry.name === "target") continue;
      const name = path.join(dir, entry.name);
      if (entry.isDirectory()) visit(name);
      else hash.update(name).update(readFileSync(name));
    }
  }
  for (const dir of directories) visit(path.join(root, dir));
  return hash.digest("hex");
}
const preservedArtifacts = [
  "packages/idp-client/src",
  "packages/management-client/src",
  "packages/device-client/src",
  "packages/storage-client/src",
  "services/idp-client",
  "services/management-client",
  "services/device-client",
  "services/storage-api-client",
  "services/model/src/http/idp",
  "services/model/src/http/management",
  "services/model/src/http/device",
  "services/model/src/http/storage_api",
];

test("storage generation keeps only current artifacts", { timeout: 600000 }, () => {
  const before = digest(currentStorageArtifacts);
  const result = spawnSync(
    process.execPath,
    [path.join(root, "scripts/generate-openapi-client.mjs"), "storage"],
    { cwd: root, stdio: "inherit", timeout: 590000 }
  );
  assert.equal(result.status, 0, result.error?.message || "Storage generation failed");
  assert.equal(digest(currentStorageArtifacts), before, "current Storage artifacts must not drift");
  for (const artifact of legacyStorageArtifacts)
    assert.ok(!existsSync(path.join(root, artifact)), `${artifact} must not be generated`);
  const index = readFileSync(path.join(root, "services/model/src/http/mod.rs"), "utf8");
  assert.match(index, /^pub mod storage_api;$/m);
  assert.doesNotMatch(index, /^pub mod storage;$/m);
});

test("failed Storage generation restores legacy and current artifacts", { timeout: 600000 }, () => {
  const before = digest(currentStorageArtifacts);
  const markers = new Map(
    legacyStorageArtifacts.map((artifact) => [
      artifact,
      `rollback-marker-${artifact.endsWith("storage-client") ? "crate" : "models"}`,
    ])
  );
  const temp = mkdtempSync(path.join(tmpdir(), "of-storage-generation-failure-"));
  try {
    for (const [artifact, marker] of markers) {
      mkdirSync(path.join(root, artifact), { recursive: true });
      writeFileSync(path.join(root, artifact, "rollback-marker.txt"), marker);
    }
    const executable = path.join(temp, "pnpm");
    writeFileSync(
      executable,
      `#!/usr/bin/env node\nconst {spawnSync} = require('node:child_process');\nconst args = process.argv.slice(2);\nif (args.includes("cargo-check")) process.exit(37);\nconst result = spawnSync(${JSON.stringify(realPnpm)}, args, {stdio:'inherit'});\nprocess.exit(result.status ?? 1);\n`
    );
    chmodSync(executable, 0o755);
    const env = { ...process.env, npm_execpath: executable };
    const cargo = spawnSync("which", ["cargo"], { encoding: "utf8" }).stdout.trim();
    const wrapper = path.join(temp, "cargo");
    writeFileSync(
      wrapper,
      `#!/usr/bin/env node\nconst {spawnSync} = require('node:child_process');\nconst args = process.argv.slice(2);\nif (args[0] === "check") process.exit(38);\nprocess.exit(spawnSync(${JSON.stringify(cargo)}, args, {stdio:'inherit'}).status ?? 1);\n`
    );
    chmodSync(wrapper, 0o755);
    env.PATH = temp + path.delimiter + env.PATH;
    const result = spawnSync(
      process.execPath,
      [path.join(root, "scripts/generate-openapi-client.mjs"), "storage"],
      { cwd: root, env, stdio: "inherit", timeout: 590000 }
    );
    assert.notEqual(result.status, 0, "injected cargo-check must fail");
    assert.equal(digest(currentStorageArtifacts), before, "current artifacts must not change");
    for (const [artifact, marker] of markers) {
      assert.equal(readFileSync(path.join(root, artifact, "rollback-marker.txt"), "utf8"), marker);
    }
  } finally {
    rmSync(temp, { recursive: true, force: true });
    for (const artifact of legacyStorageArtifacts) {
      rmSync(path.join(root, artifact), { recursive: true, force: true });
    }
  }
});
for (const failure of ["invalid-schema", "generate", "biome", "tsc", "cargo-fmt", "cargo-check"]) {
  test(`${failure} leaves both-language artifacts intact`, {
    timeout: 180000,
  }, () => {
    const temp = mkdtempSync(path.join(tmpdir(), "of-generation-failure-"));
    const before = digest(preservedArtifacts);
    try {
      const executable = path.join(temp, "pnpm");
      writeFileSync(
        executable,
        `#!/usr/bin/env node\nconst {spawnSync} = require('node:child_process');\nconst args = process.argv.slice(2);\nif (args.includes(${JSON.stringify(failure)})) process.exit(37);\nconst result = spawnSync(${JSON.stringify(realPnpm)}, args, {stdio:'inherit'});\nprocess.exit(result.status ?? 1);\n`
      );
      chmodSync(executable, 0o755);
      const env = { ...process.env, npm_execpath: executable };
      if (failure.startsWith("cargo-")) {
        const cargo = spawnSync("which", ["cargo"], {
          encoding: "utf8",
        }).stdout.trim();
        const wrapper = path.join(temp, "cargo");
        writeFileSync(
          wrapper,
          `#!/usr/bin/env node\nconst {spawnSync} = require('node:child_process');\nconst args = process.argv.slice(2);\nif (args[0] === ${JSON.stringify(failure.slice(6))}) process.exit(38);\nprocess.exit(spawnSync(${JSON.stringify(cargo)}, args, {stdio:'inherit'}).status ?? 1);\n`
        );
        chmodSync(wrapper, 0o755);
        env.PATH = temp + path.delimiter + env.PATH;
      }
      if (failure === "invalid-schema") {
        const spec = JSON.parse(readFileSync(path.join(root, "openapi/idp.json")));
        spec.paths["/broken"] = {
          get: {
            responses: {
              200: {
                description: "invalid reference",
                content: {
                  "application/json": {
                    schema: {
                      $ref: "#/components/schemas/Missing",
                    },
                  },
                },
              },
            },
          },
        };
        env.OPENAPI_SPEC_FILE = path.join(temp, "invalid.json");
        writeFileSync(env.OPENAPI_SPEC_FILE, JSON.stringify(spec));
      }
      const result = spawnSync(
        process.execPath,
        [path.join(root, "scripts/generate-openapi-client.mjs"), "idp"],
        { cwd: root, env, encoding: "utf8", timeout: 170000 }
      );
      assert.notEqual(result.status, 0, result.stdout + result.stderr);
      assert.equal(
        digest(preservedArtifacts),
        before,
        "failed generation must not alter any prior SDK"
      );
      assert.ok(!readdirSync(root).some((name) => name.startsWith(".openapi-generation-")));
    } finally {
      rmSync(temp, { recursive: true, force: true });
    }
  });
}

for (const failure of ["check", "fetch"]) {
  test(`cold SDK cache fetch precedes offline checking and preserves artifacts on ${failure} failure`, () => {
    const temp = mkdtempSync(path.join(tmpdir(), "of-generation-cold-"));
    const before = digest(preservedArtifacts);
    try {
      const log = path.join(temp, "cargo.jsonl");
      const pnpm = path.join(temp, "pnpm");
      writeFileSync(
        pnpm,
        `#!/usr/bin/env node
const {cpSync, readFileSync, readdirSync, rmSync, writeFileSync} = require("node:fs");
const path = require("node:path");
const args = process.argv.slice(2);
if (args.includes("generate")) {
    const language = args[args.indexOf("-g") + 1];
    const output = args[args.indexOf("-o") + 1];
    cpSync(path.join(${JSON.stringify(root)}, language === "rust" ? "services/idp-client" : "packages/idp-client/src"), output, {recursive: true});
    if (language === "rust") {
        const models = path.join(output, "src/models");
        rmSync(models, {recursive: true});
        cpSync(path.join(${JSON.stringify(root)}, "services/model/src/http/idp"), models, {recursive: true});
        for (const file of readdirSync(models)) {
            const target = path.join(models, file);
            const source = readFileSync(target, "utf8").replace(/#\\[cfg\\(not\\(feature = "std"\\)\\)\\]\\nuse alloc::[^;]+;\\n/g, "").replaceAll("use crate::http::idp as models;", "use crate::models;").replaceAll("use core::fmt;\\n", "").replaceAll("fmt::", "std::fmt::");
            writeFileSync(target, source);
        }
    }
}
`
      );
      const cargo = path.join(temp, "cargo");
      writeFileSync(
        cargo,
        `#!/usr/bin/env node
const {appendFileSync, readFileSync} = require("node:fs");
const path = require("node:path");
const args = process.argv.slice(2);
const lock = readFileSync(path.join(${JSON.stringify(root)}, "Cargo.lock"), "utf8");
appendFileSync(${JSON.stringify(log)}, JSON.stringify({args, lock}) + String.fromCharCode(10));
if (args[0] === ${JSON.stringify(failure)}) process.exit(39);
`
      );
      chmodSync(pnpm, 0o755);
      chmodSync(cargo, 0o755);
      const result = spawnSync(
        process.execPath,
        [path.join(root, "scripts/generate-openapi-client.mjs"), "idp"],
        {
          cwd: root,
          env: {
            ...process.env,
            npm_execpath: pnpm,
            PATH: temp + path.delimiter + process.env.PATH,
          },
          encoding: "utf8",
          timeout: 30000,
        }
      );
      assert.match(result.stderr, /cargo failed \(39\)/);
      const calls = readFileSync(log, "utf8")
        .trim()
        .split("\n")
        .map((line) => JSON.parse(line));
      const fetch = calls.findIndex((call) => call.args[0] === "fetch");
      const check = calls.findIndex((call) => call.args[0] === "check");
      assert.ok(fetch >= 0, "fetch SDK dependencies before offline checking on a cold cache");
      assert.equal(calls[fetch].lock, readFileSync(path.join(root, "Cargo.lock"), "utf8"));
      if (failure === "fetch") {
        assert.equal(check, -1, "failed acquisition must stop before checking or publication");
      } else {
        assert.ok(fetch < check);
        assert.deepEqual(calls[fetch].args, ["fetch"]);
        assert.ok(calls[check].args.includes("--offline"));
      }
      assert.equal(digest(preservedArtifacts), before);
      assert.ok(!readdirSync(root).some((name) => name.startsWith(".openapi-generation-")));
    } finally {
      rmSync(temp, { recursive: true, force: true });
    }
  });
}
