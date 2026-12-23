import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdir, readFile } from "node:fs/promises";

import { promisify } from "node:util";

export const seed = new URL("./fixtures/bitwarden-synthetic.json", import.meta.url);
export const release = "2026.11.0";
export const exportPassword = "synthetic-bitwarden-file-password";
const exec = promisify(execFile);

interface Transfer {
  folders: { id: string; name: string }[];
  items: {
    folderId: string | null;
    type: number;
    name: string;
    notes: string;
    favorite: boolean;
    login?: { uris: { uri: string }[]; username: string; password: string };
    secureNote?: { type: number };
  }[];
}

export function content(json: string) {
  const { folders, items } = JSON.parse(json) as Transfer;
  return {
    folders: folders.map(({ name }) => name).sort(),
    items: items
      .map(({ folderId, type, name, notes, favorite, login, secureNote }) => ({
        folder: folderId ? (folders.find(({ id }) => id === folderId)?.name ?? folderId) : null,
        type,
        name,
        notes,
        favorite,
        login: login && {
          uris: login.uris.map(({ uri }) => uri),
          username: login.username,
          password: login.password,
        },
        secureNote: secureNote?.type,
      }))
      .sort((a, b) => a.name.localeCompare(b.name)),
  };
}

export function disposableAccounts(needsDestination: boolean) {
  assert.equal(process.env["OF_BW_DISPOSABLE"], "1", "Explicit disposable test opt-in required");
  const server = new URL(process.env["OF_BW_SERVER"] ?? "");
  assert(
    server.protocol === "https:" &&
      ["127.0.0.1", "[::1]", "localhost"].includes(server.hostname) &&
      !server.username &&
      !server.password &&
      server.pathname === "/" &&
      !server.search &&
      !server.hash,
    "Use a dedicated HTTPS loopback Bitwarden test server origin"
  );
  function account(role: "SOURCE" | "DESTINATION") {
    const email = process.env[`OF_BW_${role}_EMAIL`];
    const password = process.env[`OF_BW_${role}_PASSWORD`];
    assert(email && password, `Set synthetic ${role} credentials`);
    assert(email.endsWith("@example.invalid"), `Use an example.invalid address for ${role}`);
    return { email, password };
  }
  const source = account("SOURCE");
  const destination = needsDestination ? account("DESTINATION") : undefined;
  assert(source.email.toLowerCase() !== destination?.email.toLowerCase(), "Use separate accounts");
  return { server: server.origin, source, destination };
}

export async function openEmptyProfile(
  profile: string,
  server: string,
  account: { email: string; password: string }
) {
  await mkdir(profile, { mode: 0o700 });
  let session = "";
  async function bw(args: string[], password?: string) {
    try {
      const { stdout } = await exec("bw", args, {
        env: {
          PATH: process.env["PATH"],
          HOME: process.env["HOME"],
          NODE_EXTRA_CA_CERTS: process.env["NODE_EXTRA_CA_CERTS"],
          BITWARDENCLI_APPDATA_DIR: profile,
          BW_SESSION: session,
          BW_NOINTERACTION: "true",
          OF_BW_TEST_PASSWORD: password,
          NO_COLOR: "1",
        },
        timeout: 8_000,
        maxBuffer: 1024 * 1024,
      });
      return stdout.trim();
    } catch {
      // CLI diagnostics may contain credentials, file contents, or a session key.
      throw new Error(`Bitwarden CLI ${args[0]} failed (8 s limit; output withheld)`);
    }
  }
  assert.equal(await bw(["--version"]), release, "Use the pinned official Bitwarden CLI release");
  await bw(["config", "server", server]);
  session = await bw(
    ["login", "--raw", account.email, "--passwordenv", "OF_BW_TEST_PASSWORD"],
    account.password
  );
  assert(session, "No Bitwarden session returned");
  const status = JSON.parse(await bw(["status"]));
  assert(
    status.serverUrl === server &&
      status.userEmail?.toLowerCase() === account.email.toLowerCase() &&
      status.status === "unlocked",
    "Unexpected server or account status"
  );
  await bw(["sync"]);
  for (const query of [["items"], ["items", "--trash"], ["organizations"], ["folders"]]) {
    const entries = JSON.parse(await bw(["list", ...query]));
    assert(Array.isArray(entries), "Invalid Bitwarden list response");
    assert(
      entries.every((entry) => query[0] === "folders" && entry.id === null),
      "Use an empty disposable vault"
    );
  }
  return bw;
}

export async function seedProfile(bw: Awaited<ReturnType<typeof openEmptyProfile>>, path: string) {
  await bw(["import", "bitwardenjson", path]);
  await bw(["sync"]);
  assert.deepEqual(
    content(await bw(["export", "--raw", "--format", "json"])),
    content(await readFile(seed, "utf8"))
  );
}
