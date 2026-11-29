import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { generateKeyPairSync } from "node:crypto";
import { once } from "node:events";
import { mkdir, mkdtemp, readdir, readFile, rm, stat, writeFile } from "node:fs/promises";
import { request } from "node:https";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { chromium, expect, type Page, test } from "@playwright/test";
import { MAX_FRAME_BYTES, unframe } from "../packages/storage-sync-client/src/protocol";
import {
  localRecord,
  localSecret,
  localVault,
  masterPassword,
  passwordManagerSignin,
  passwordManagerWhileWaiting,
} from "./password-manager-setup";
import { verifyCommitDrivenSql } from "./sdk-commit-sync";

const owners = ["idp", "device", "storage"] as const;
const cwd = fileURLToPath(new URL("../", import.meta.url));
const username = "operator@setup.test";
const password = "a new installation password";

async function freePort() {
  const server = createServer().listen(0, "127.0.0.1");
  await once(server, "listening");
  const address = server.address();
  server.close();
  await once(server, "close");
  if (!address || typeof address === "string") throw new Error("No loopback port");
  return address.port;
}

function run(command: string, args: string[], env: NodeJS.ProcessEnv = process.env) {
  return execFileSync(command, args, {
    cwd,
    env,
    stdio: ["ignore", "pipe", "pipe"],
  })
    .toString()
    .trim();
}

async function tlsFixture(root: string) {
  const files = (name: string) => resolve(root, name);
  run("openssl", [
    "req",
    "-x509",
    "-newkey",
    "ec",
    "-pkeyopt",
    "ec_paramgen_curve:P-256",
    "-nodes",
    "-days",
    "1",
    "-subj",
    "/CN=Create E2E CA",
    "-keyout",
    files("ca.key"),
    "-out",
    files("ca.pem"),
  ]);
  run("openssl", [
    "req",
    "-new",
    "-newkey",
    "ec",
    "-pkeyopt",
    "ec_paramgen_curve:P-256",
    "-nodes",
    "-subj",
    "/CN=unified.localhost",
    "-keyout",
    files("tls.key"),
    "-out",
    files("tls.csr"),
  ]);
  await writeFile(
    files("tls.ext"),
    "basicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:of.localhost,DNS:unified.localhost,DNS:password-manager.localhost,DNS:*.of.localhost,DNS:*.unified.localhost,DNS:*.password-manager.localhost,DNS:remote.localhost,DNS:*.remote.localhost,DNS:remote-ui.localhost,DNS:*.remote-ui.localhost\n"
  );
  run("openssl", [
    "x509",
    "-req",
    "-in",
    files("tls.csr"),
    "-CA",
    files("ca.pem"),
    "-CAkey",
    files("ca.key"),
    "-CAcreateserial",
    "-days",
    "1",
    "-extfile",
    files("tls.ext"),
    "-out",
    files("tls.pem"),
  ]);
  const home = files("browser-home");
  const nssDb = resolve(home, ".pki/nssdb");
  await mkdir(nssDb, { recursive: true });
  run("certutil", ["-N", "-d", `sql:${nssDb}`, "--empty-password"]);
  run("certutil", [
    "-A",
    "-d",
    `sql:${nssDb}`,
    "-n",
    "Create E2E CA",
    "-t",
    "C,,",
    "-i",
    files("ca.pem"),
  ]);
  return {
    home,
    ca: files("ca.pem"),
    key: files("tls.key"),
    certificate: files("tls.pem"),
  };
}

function status(url: string, ca: Buffer): Promise<number> {
  return new Promise((done) => {
    const req = request(url, { ca, timeout: 1_000 }, (res) => {
      res.resume();
      done(res.statusCode ?? 0);
    });
    req.on("error", () => done(0));
    req.on("timeout", () => req.destroy());
    req.end();
  });
}

async function stop(child: ChildProcess | undefined) {
  if (!child?.pid || child.exitCode !== null || child.signalCode !== null) return;
  const exited = once(child, "exit");
  process.kill(-child.pid, "SIGTERM");
  if (await Promise.race([exited.then(() => false), delay(10_000, true, { ref: false })])) {
    process.kill(-child.pid, "SIGKILL");
    await exited;
  }
}

async function code(path: string, raw = false) {
  const text = await readFile(path, "utf8");
  const value = raw ? text : text.split("\n")[1];
  if (!value || !/^[a-f0-9]{64}$/.test(value) || (await stat(path)).mode & 0o077) {
    throw new Error("Setup code not available through protected local management");
  }
  return value;
}

async function launchNode(root: string) {
  const tls = await tlsFixture(root);
  const ca = await readFile(tls.ca);
  const port = await freePort();
  const data = resolve(root, "node");
  const env = { ...process.env };
  for (const name of Object.keys(env)) {
    if (
      name.startsWith("PUBLIC_") ||
      name.startsWith("PORTLESS_") ||
      name === "PORT" ||
      name === "RUST_MIN_STACK"
    ) {
      delete env[name];
    }
  }
  Object.assign(env, {
    PORTLESS_STATE_DIR: resolve(root, "proxy"),
    PORTLESS_PORT: String(port),
    PORTLESS_SYNC_HOSTS: "0",
    SSL_CERT_FILE: tls.ca,
    NODE_EXTRA_CA_CERTS: tls.ca,
  });
  let backend: ChildProcess | undefined;
  const children: ChildProcess[] = [];
  const launch = (command: string, args: string[], extraEnv?: NodeJS.ProcessEnv) => {
    const child = spawn(command, args, {
      cwd,
      env: { ...env, ...extraEnv },
      detached: true,
      stdio: "inherit",
    });
    children.push(child);
    return child;
  };
  const close = () => Promise.all(children.reverse().map(stop));
  try {
    launch("pnpm", [
      "exec",
      "portless",
      "proxy",
      "start",
      "--foreground",
      "--port",
      String(port),
      "--cert",
      tls.certificate,
      "--key",
      tls.key,
    ]);
    await expect.poll(() => status(`https://unified.localhost:${port}`, ca)).not.toBe(0);
    const url = (name: string) => run("pnpm", ["exec", "portless", "get", name], env);
    const base = url("unified");
    const app = url("of");
    const pm = url("password-manager");
    const ready = (url: string) =>
      expect.poll(() => status(url, ca), { timeout: 60_000 }).toBe(200);
    const startBackend = async () => {
      // Match the seeded runner's stack allowance for backend SQL workloads.
      const stack = { RUST_MIN_STACK: "67108864" };
      const { E2E_BACKEND_BIN: binary } = process.env;
      backend = binary
        ? launch(
            "pnpm",
            ["exec", "portless", "run", "--name", "unified", binary, "setup", "--data-dir", data],
            stack
          )
        : launch("just", ["unified", "--data-dir", data], stack);
      await ready(`${base}/setup/node`);
    };
    await startBackend();
    // Keep workspace .env overrides from selecting a developer's running Node.
    const nodeEnv = {
      PUBLIC_UNIFIED_ORIGIN: base,
      PUBLIC_IDP_BASE_URL: `${base}/idp`,
      PUBLIC_DEVICE_BASE_URL: `${base}/device`,
      PUBLIC_MANAGEMENT_BASE_URL: `${base}/management`,
      PUBLIC_STORAGE_BASE_URL: `${base}/storage`,
    };
    launch("pnpm", ["--filter", "@ofsdk/app", "dev"], {
      ...nodeEnv,
      PUBLIC_URL: app,
    });
    launch("pnpm", ["--filter", "@ofsdk/password-manager", "dev"], {
      ...nodeEnv,
      PUBLIC_URL: pm,
      PUBLIC_NODE_SETUP_URL: `${app}/setup`,
    });
    await ready(app);
    await ready(pm);
    const browser = await chromium.launch({
      env: { ...process.env, HOME: tls.home },
    });
    return {
      data,
      base,
      app,
      pm,
      ca,
      url,
      launch,
      ready,
      browser,
      restart: async () => {
        await stop(backend);
        await startBackend();
      },
      close: async () => {
        await browser.close();
        await close();
      },
    };
  } catch (error) {
    await close();
    throw error;
  }
}

const nodeTest = test.extend<{ node: Awaited<ReturnType<typeof launchNode>> }>({
  node: async ({ browserName }, use) => {
    expect(browserName).toBe("chromium");

    const root = await mkdtemp(resolve(tmpdir(), "of-first-run-"));
    try {
      const node = await launchNode(root);
      try {
        await use(node);
      } finally {
        await node.close();
      }
    } finally {
      await rm(root, { recursive: true, force: true });
    }
  },
});

function descriptor(page: Page, base: string) {
  return page.evaluate(
    async (base) => (await fetch(`${base}/setup/node`, { cache: "no-store" })).json(),
    base
  );
}

async function select(page: Page, base: string, choice: "create" | "join", code?: string) {
  return page.evaluate(
    async ({ base, choice, code }) =>
      (
        await fetch(`${base}/setup/node/choice`, {
          method: "POST",
          headers: {
            "Content-Type": "application/json",
            ...(code && { Authorization: `Setup ${code}` }),
          },
          body: JSON.stringify(choice),
        })
      ).status,
    { base, choice, code }
  );
}

async function choose(
  page: Page,
  node: { app: string; base: string; data: string },
  choice: "create" | "join"
) {
  await page.goto(node.app);
  await expect(page.getByRole("heading", { name: "Set up this Node" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Start a new Installation" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Join an existing Installation" })).toBeVisible();
  expect(await descriptor(page, node.base)).toEqual({
    state: "awaiting_choice",
  });
  expect(await select(page, node.base, choice)).toBe(401);
  for (const owner of owners) {
    await expect(stat(resolve(node.data, `${owner}.setup-host`))).rejects.toMatchObject({
      code: "ENOENT",
    });
  }
  const nodeCode = await code(resolve(node.data, "node-admission/state"), true);
  await page.getByLabel("Node setup code", { exact: true }).fill(nodeCode);
  await page
    .getByRole("button", {
      name: choice === "create" ? "Start a new Installation" : "Join an existing Installation",
    })
    .click();
  await expect(page).toHaveURL(
    `${node.app}/setup/${choice === "create" ? "installation" : "join"}`
  );
  expect(await select(page, node.base, choice === "create" ? "join" : "create", nodeCode)).toBe(
    409
  );
  return nodeCode;
}

// Reject only the local binding write, not vault history or the server transaction.
async function rejectNextBindingWrite(page: Page, databaseName?: string) {
  await page.evaluate((name) => {
    const put = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (value, key) {
      if (
        this.name === "records" &&
        (!name || this.transaction.db.name === `ofdb:sql:${name}`) &&
        Array.isArray(key) &&
        key[0] === "ofdb:local:initial-restore"
      ) {
        IDBObjectStore.prototype.put = put;
        throw new DOMException("Injected binding write failure", "QuotaExceededError");
      }
      return put.call(this, value, key);
    };
  }, databaseName);
}

async function rejectStorageChanges(page: Page, keys: string[] | "all") {
  await page.evaluate((keys) => {
    const remove = Storage.prototype.removeItem;
    const set = Storage.prototype.setItem;
    const clear = Storage.prototype.clear;
    function reject(storage: Storage, key: string) {
      if (storage === localStorage && (keys === "all" || keys.includes(key)))
        throw new DOMException("Injected localStorage failure", "SecurityError");
    }
    Storage.prototype.removeItem = function (key) {
      reject(this, key);
      remove.call(this, key);
    };
    Storage.prototype.setItem = function (key, value) {
      reject(this, key);
      set.call(this, key, value);
    };
    Storage.prototype.clear = function () {
      reject(this, "");
      clear.call(this);
    };
  }, keys);
}

nodeTest(
  "default Create retains the Installation and supports guarded vault upload, restore, and commit-driven sync",
  async ({ node }, testInfo) => {
    testInfo.setTimeout(480_000);
    const { app, base, browser, ca, data, pm } = node;
    const idp = `${base}/idp`;
    const storage = `${base}/storage`;
    const page = await browser.newPage();
    const pmPage = await browser.newPage();
    const vaultId = await passwordManagerWhileWaiting(pmPage, pm, base, app);
    const nodeCode = await choose(page, node, "create");
    await expect(page.getByLabel("Administrator username", { exact: true })).toBeVisible();
    await expect(page.getByLabel(/setup code/i)).toHaveCount(0);
    await expect.poll(() => descriptor(page, base)).toEqual({ state: "creating" });
    for (const owner of owners) {
      await expect(stat(resolve(data, owner))).rejects.toMatchObject({
        code: "ENOENT",
      });
    }

    const endpoint = `${base}/setup/node/create`;
    const submit = (origin: string, setupCode?: string) =>
      api(endpoint, ca, {
        method: "POST",
        headers: {
          Origin: origin,
          "Content-Type": "application/json",
          ...(setupCode && { Authorization: `Setup ${setupCode}` }),
        },
        body: JSON.stringify({ administrator: username, password }),
      });
    expect((await submit(app)).status).toBe(401);
    const denied = await submit(pm, nodeCode);
    expect(denied.status).toBe(403);
    expect(denied.origin).toBeUndefined();
    const intent = await api(`${endpoint}/intent`, ca, {
      method: "POST",
      headers: { Origin: app, Authorization: `Setup ${nodeCode}` },
    });
    expect(intent.status).toBe(204);

    const expectNoOwnerSetupRoutes = async () => {
      for (const owner of owners) {
        for (const [method, routes] of [
          ["GET", ["status", "public"]],
          ["POST", ["admission", "create", "intent", "cancel", "challenge", "register"]],
        ] as const) {
          for (const route of routes) {
            const path = `/${owner}/setup/owner/${route}`;
            const { status } = await api(`${base}${path}`, ca, {
              method,
              headers: { Origin: app },
            });
            expect(status, `${method} ${path}`).toBe(404);
          }
        }
      }
    };
    await expectNoOwnerSetupRoutes();

    let streams = 0;
    let snapshots = 0;
    page.on("request", (request) => {
      if (request.url() === `${base}/setup/node/events`) streams += 1;
      if (request.url() === `${base}/setup/node`) snapshots += 1;
    });
    await page.getByLabel("Administrator username", { exact: true }).fill(username);
    await page.getByLabel("Administrator password", { exact: true }).fill(password);
    const [accepted] = await Promise.all([
      page.waitForResponse((res) => res.url() === endpoint && res.request().method() === "POST"),
      page.getByRole("button", { name: "Create", exact: true }).click(),
    ]);
    expect(accepted.status()).toBe(202);
    await expect(page).toHaveURL(`${app}/signin`, { timeout: 60_000 });
    expect(streams).toBe(1);
    expect(snapshots).toBeLessThanOrEqual(2);
    expect((await readdir(data)).sort()).toEqual(["unified.redb"]);
    expect(await descriptor(page, base)).toEqual({
      state: "ready",
      idp,
      storage,
      login_client: {
        client_id: expect.stringMatching(/\S/),
        scopes: expect.arrayContaining(["openid"]),
      },
    });
    const ready = await descriptor(page, base);
    const signIn = async (name: string, credential: string) => {
      await page.getByLabel("Username", { exact: true }).fill(name);
      await page.getByLabel("Password", { exact: true }).fill(credential);
      const response = page.waitForResponse(
        (res) =>
          new URL(res.url()).pathname === "/idp/oauth2/token" && res.request().method() === "POST"
      );
      await page.getByRole("button", { name: "Sign in", exact: true }).click();
      const token = await response;
      expect(new URLSearchParams(token.request().postData() ?? "").get("client_id")).toBe(
        ready.login_client.client_id
      );
      return token.ok() ? ((await token.json()).access_token as string) : null;
    };
    expect(await signIn("admin@local.test", "password")).toBeNull();
    expect(await signIn(username, password)).toEqual(expect.any(String));
    await expect(page).not.toHaveURL(`${app}/signin`);
    await page.goto(`${app}/applications`);
    const applicationRows = page.locator("tbody tr");
    await expect(applicationRows).toHaveCount(3);
    const applicationList = page.locator("tbody");
    for (const name of ["idp", "management", "storage"])
      await expect(applicationList.getByRole("link", { name, exact: true })).toBeVisible();
    for (const uri of [idp, `${base}/device`, storage])
      await expect(applicationList.getByRole("cell", { name: uri, exact: true })).toBeVisible();
    await expect(applicationList).not.toContainText("Independent");
    await expect(applicationList).not.toContainText("/infrastructure");
    await applicationList.getByRole("link", { name: "idp", exact: true }).click();
    await expect(page.getByRole("cell", { name: "admin", exact: true })).toBeVisible();
    for (const permission of [
      "idp.clients.read",
      "idp.clients.create",
      "idp.clients.update",
      "idp.clients.delete",
    ])
      await expect(page.getByRole("cell", { name: permission, exact: true })).toHaveCount(1);
    const adminRole = page.getByRole("row").filter({
      has: page.getByRole("cell", { name: "admin", exact: true }),
    });
    await adminRole.getByRole("button", { name: "Edit", exact: true }).click();
    const editRole = page.getByRole("dialog", {
      name: "Edit Role",
      exact: true,
    });
    for (const permission of [
      "idp.clients.read",
      "idp.clients.create",
      "idp.clients.update",
      "idp.clients.delete",
    ])
      await expect(editRole.getByRole("checkbox", { name: permission, exact: true })).toBeChecked();
    await editRole.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect(
      page.getByRole("link", {
        name: ready.login_client.client_id,
        exact: true,
      })
    ).toBeVisible();
    await page.goto(`${app}/users`);
    await page.getByRole("row").filter({ hasText: username }).getByRole("link").first().click();
    const assignedRoles = page.getByRole("table");
    await expect(
      assignedRoles.getByRole("cell", {
        name: "Installation-wide",
        exact: true,
      })
    ).toBeVisible();
    await expect(assignedRoles.getByRole("cell", { name: "idp", exact: true })).toBeVisible();
    await expect(assignedRoles.getByRole("cell", { name: "admin", exact: true })).toHaveCount(2);
    await expect(assignedRoles).not.toContainText("local-client-reader");
    await page.goto(`${app}/clients/${ready.login_client.client_id}`);
    await expect(page.getByRole("region", { name: "Client", exact: true })).toContainText(
      "Management UI - Operator login"
    );
    await node.restart();
    await expect
      .poll(() => descriptor(page, base).catch(() => undefined), {
        timeout: 60_000,
      })
      .toEqual(ready);
    await expectNoOwnerSetupRoutes();
    await page.goto(app);
    await expect(page.getByRole("heading", { name: "Dashboard", exact: true })).toBeVisible();
    await page.goto(`${app}/signin`);
    const operatorToken = await signIn(username, password);
    expect(operatorToken).toEqual(expect.any(String));
    if (!operatorToken) throw new Error("Missing operator token");
    expect(await status(`${idp}/.well-known/openid-configuration`, ca)).toBe(200);
    for (const endpoint of [
      `${base}/setup/node`,
      `${idp}/.well-known/openid-configuration`,
      `${storage}/health`,
    ]) {
      expect((await api(endpoint, ca, { headers: { Origin: pm } })).origin).toBe(pm);
      expect(
        (
          await api(endpoint, ca, {
            headers: { Origin: "https://other.localhost" },
          })
        ).origin
      ).toBeUndefined();
    }
    expect(await descriptor(pmPage, base)).toEqual(ready);
    const pmSession = await passwordManagerSignin(
      pmPage,
      { origin: pm, idp, storage, username, password },
      true
    );
    const owner = installationOwner(base, ca);
    const operator = {
      clientId: ready.login_client.client_id as string,
      accessToken: operatorToken,
    };
    const read = await owner.exchange(pmSession, "storage:databases", "read");
    const databases = () => owner.json<{ id: string }[]>(`${storage}/databases`, read);
    const user = await owner.json<{ sub: string }>(`${idp}/userinfo`, pmSession.accessToken);

    await pmPage.getByRole("button", { name: "Lock vault" }).click();
    const vault = pmPage.getByRole("button", { name: new RegExp(localVault) });
    await expect(vault).toContainText(`ID: ${vaultId}`);
    const connect = pmPage.getByRole("button", {
      name: "Connect local database",
    });
    const destination = pmPage.getByRole("region", {
      name: "Confirm sync destination",
    });
    const confirm = destination.getByRole("button", {
      name: "Confirm and upload",
    });
    const retry = destination.getByRole("button", {
      name: "Retry first upload",
    });
    await connect.click();
    await expect(destination).toContainText(idp);
    await expect(destination).toContainText(user.sub);
    await expect(destination).toContainText(pm);
    await expect(destination).toContainText(storage);
    const lookup = `${storage}/databases/by-creation-key?creation_key=password-manager-local-v1`;
    expect((await owner.call(lookup, read, "GET")).status).toBe(404);
    expect(await databases()).toEqual([]);
    await confirm.click();
    const selectionError = destination.getByRole("alert");
    await expect(selectionError).toContainText("Only that owner can set Selection");
    await expect(selectionError).toContainText("read access to this Resource");
    await expect(selectionError).toContainText("devices.select permission for this Application");
    const catalog = await databases();
    expect(catalog).toHaveLength(1);
    const resourceId = catalog[0]?.id;
    if (!resourceId) throw new Error("Missing ensured Resource");
    await expect(destination).not.toContainText(resourceId);
    const resource = `${storage}/databases/${resourceId}`;
    const query = (...statements: string[]) =>
      owner.call(`${resource}/sql`, read, "POST", {
        statements: statements.map((sql) => ({ sql, params: [] })),
      });
    expect((await query("SELECT id FROM vaults")).status).toBe(400);

    // Only this fresh fixture has exactly one approved Device: the serving Node.
    const device = `${base}/device`;
    const operatorDevice = await owner.exchange(operator, device);
    const devices = await owner.json<{ id: string; state: string }[]>(
      `${device}/devices`,
      operatorDevice
    );
    expect(devices).toEqual([
      expect.objectContaining({ id: expect.any(String), state: "approved" }),
    ]);
    const deviceId = devices[0]?.id;
    if (!deviceId) throw new Error("Missing serving Device");
    const { applicationId } = await owner.json<{ applicationId: string }>(resource, read);
    const management = await owner.exchange(operator, "idp-management");
    const policy = `${base}/management/applications/${applicationId}`;
    const role = await owner.json<{ id: string }>(`${policy}/roles`, management, "POST", {
      name: "Select vault Resource",
    });
    const permission = await owner.json<{ id: string }>(
      `${policy}/permissions`,
      management,
      "POST",
      { name: "devices.select" }
    );
    for (const assignment of [
      `${policy}/roles/${role.id}/permissions/${permission.id}`,
      `${policy}/users/${user.sub}/roles/${role.id}`,
    ]) {
      const response = await owner.call(assignment, management, "POST");
      expect(response.status, response.body).toBeLessThan(300);
    }
    const pmDevice = await owner.exchange(pmSession, device);
    const select = () =>
      owner.call(`${device}/devices/${deviceId}/selection`, pmDevice, "PUT", {
        applicationId,
        id: resourceId,
        kind: "database",
        storageAccessToken: read,
      });
    const selected = await select();
    expect(selected.status, selected.body).toBe(204);

    await rejectNextBindingWrite(pmPage);
    await retry.click();
    const retrySave = pmPage.getByRole("button", { name: "Retry local save" });
    await expect(retrySave).toBeVisible();
    await pmPage.reload();
    await expect(retrySave).toBeVisible();
    const blockedRequests: string[] = [];
    const backendRoutes = `${base}/**`;
    await pmPage.route(backendRoutes, (route) => {
      blockedRequests.push(route.request().url());
      return route.abort();
    });
    const blockedSockets: string[] = [];
    pmPage.on("websocket", (socket) => blockedSockets.push(socket.url()));
    const receiptKey = "password-manager-v1:storage-binding:upload-receipt";
    const receipt = await pmPage.evaluate((key) => localStorage.getItem(key), receiptKey);
    if (!receipt) throw new Error("Missing pending upload receipt");
    expect(JSON.parse(receipt)).toMatchObject({
      loginState: expect.any(String),
      clientId: expect.any(String),
      creationKey: "password-manager-local-v1",
      binding: {
        id: resourceId,
        confirmationId: expect.any(String),
        verification: [],
      },
    });
    await pmPage.evaluate(async (key) => {
      const fixture = "/src/test/binding-browser-fixture.ts";
      const {
        binding: { namespace },
      } = JSON.parse(localStorage.getItem(key) ?? "null");
      await (await import(fixture)).writeCompetingBinding(namespace);
    }, receiptKey);
    await retrySave.click();
    await expect(pmPage.getByRole("alert")).toContainText("a competing local binding was kept");
    await expect(pmPage.getByText("Linked to Storage.", { exact: true })).toBeVisible();
    expect(await pmPage.evaluate((key) => localStorage.getItem(key), receiptKey)).toBe(receipt);
    // Clear only the fixture binding to restore the empty revision needed by the receipt.
    await pmPage.evaluate(async () => {
      const fixture = "/src/test/binding-browser-fixture.ts";
      await (await import(fixture)).removeCompetingBinding();
    });
    await pmPage.unroute(backendRoutes);
    await pmPage.reload();
    await expect(retrySave).toBeVisible();
    blockedRequests.length = 0;
    await pmPage.route(backendRoutes, (route) => {
      blockedRequests.push(route.request().url());
      return route.abort();
    });
    await retrySave.click();
    await expect(pmPage.getByText("Linked to Storage.", { exact: true })).toBeVisible();
    expect(blockedSockets.filter((url) => url.startsWith(base.replace(/^http/, "ws")))).toEqual([]);
    expect(blockedRequests).toEqual([]);
    expect(await pmPage.evaluate((key) => localStorage.getItem(key), receiptKey)).toBeNull();
    await pmPage.unroute(backendRoutes);
    await expect(pmPage.getByRole("button", { name: "Sync now", exact: true })).toHaveCount(0);
    const reattach = (page: Page) => page.getByRole("button", { name: "Reattach sync" });
    const complete = (page: Page) => page.getByText("Sync complete.", { exact: true });
    await reattach(pmPage).click();
    await expect(complete(pmPage)).toBeVisible();
    expect(await databases()).toEqual(catalog);
    const remote = () =>
      query(
        "SELECT id, authentication FROM vaults",
        "SELECT vault_id, ciphertext, nonce FROM secrets"
      );
    let saved = await remote();
    expect(saved.status, saved.body).toBe(200);
    const { results } = JSON.parse(saved.body);
    expect(results[0].rows).toEqual([
      [
        { type: "text", value: vaultId },
        { type: "text", value: expect.any(String) },
      ],
    ]);
    expect(JSON.parse(results[0].rows[0][1].value)).toEqual({
      version: 1,
      ciphertext: expect.stringMatching(/^[A-Za-z0-9+/]+=*$/),
      nonce: expect.stringMatching(/^[A-Za-z0-9+/]{16}$/),
    });
    expect(results[1].rows).toEqual([
      [
        { type: "text", value: vaultId },
        { type: "text", value: expect.stringMatching(/^[A-Za-z0-9+/]+=*$/) },
        { type: "text", value: expect.stringMatching(/^[A-Za-z0-9+/]{16}$/) },
      ],
    ]);
    for (const plaintext of [localRecord, localSecret, masterPassword])
      expect(saved.body).not.toContain(plaintext);

    await node.restart();
    await expect.poll(() => descriptor(page, base).catch(() => undefined)).toEqual(ready);
    await pmPage.reload();
    const linked = pmPage.getByText("Linked to Storage.", { exact: true });
    await expect(linked).toBeVisible();
    await expect(connect).toHaveCount(0);
    // Expire the client's cached token without changing the real IdP clock.
    await pmPage.clock.setFixedTime(Date.now() + 30 * 24 * 60 * 60 * 1000);
    const renewed = pmPage.waitForResponse(
      (response) =>
        response.url() === `${idp}/oauth2/token` &&
        new URLSearchParams(response.request().postData() ?? "").get("grant_type") ===
          "refresh_token"
    );
    await reattach(pmPage).click();
    expect((await renewed).ok()).toBe(true);
    await expect(complete(pmPage)).toBeVisible();
    await pmPage.reload();
    await expect(reattach(pmPage)).toBeVisible();
    expect(await databases()).toEqual(catalog);
    expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(saved.body));

    const firstUploadSockets = () =>
      blockedSockets.filter((url) => url.startsWith(base.replace(/^http/, "ws"))).length;
    const editUploadedNote = async (notes: string) => {
      await vault.click();
      await pmPage.getByLabel("Master password", { exact: true }).fill(masterPassword);
      await pmPage.getByRole("button", { name: "Unlock", exact: true }).click();
      await pmPage.getByRole("button", { name: localRecord, exact: true }).click();
      await pmPage
        .getByRole("region", { name: "Item details" })
        .getByRole("button", { name: "Edit", exact: true })
        .click();
      const field = pmPage.getByLabel("Notes", { exact: true });
      const previous = await field.inputValue();
      await field.fill(notes);
      await pmPage.getByRole("button", { name: "Save changes" }).click();
      await expect(pmPage.getByRole("button", { name: "Save changes" })).toHaveCount(0);
      await pmPage.getByRole("button", { name: "Lock vault" }).click();
      return previous;
    };
    // A restored login and a committed edit cannot activate sync after reload or detach.
    const beforeActivation = firstUploadSockets();
    await expect(pmPage.getByText(resourceId, { exact: false })).toHaveCount(0);
    const detachedNote = "Local edit while sync is detached";
    expect(await editUploadedNote(detachedNote)).toBe(localSecret);
    expect(firstUploadSockets()).toBe(beforeActivation);
    expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(saved.body));
    await reattach(pmPage).click();
    await expect(complete(pmPage)).toBeVisible();
    const resumed = await remote();
    expect(resumed.status, resumed.body).toBe(200);
    expect(resumed.body).not.toBe(saved.body);
    expect(resumed.body).not.toContain(detachedNote);
    await pmPage.getByRole("button", { name: "Detach sync" }).click();
    const afterDetach = firstUploadSockets();
    expect(await editUploadedNote(localSecret)).toBe(detachedNote);
    expect(firstUploadSockets()).toBe(afterDetach);
    expect((await remote()).body).toBe(resumed.body);
    await reattach(pmPage).click();
    await expect(complete(pmPage)).toBeVisible();
    saved = await remote();
    expect(saved.status, saved.body).toBe(200);
    expect(saved.body).not.toBe(resumed.body);
    for (const plaintext of [localRecord, localSecret, masterPassword])
      expect(saved.body).not.toContain(plaintext);
    await pmPage.getByRole("button", { name: "Detach sync" }).click();

    const findRemote = (page: Page) => page.getByRole("button", { name: "Find remote database" });
    const confirmRestore = (page: Page) =>
      page.getByRole("button", { name: "Restore database", exact: true });
    const writeCatalog = await owner.exchange(pmSession, "storage:databases", "write");
    const sameName = await owner.call(`${storage}/databases`, writeCatalog, "POST", {
      name: "Password Manager local database",
    });
    expect(sameName.status, sameName.body).toBe(201);
    expect(await owner.json<{ id: string }>(lookup, read)).toMatchObject({
      id: resourceId,
    });
    const catalogWithDuplicateName = await databases();
    expect(catalogWithDuplicateName).toHaveLength(2);
    await expect(findRemote(pmPage)).toHaveCount(0);
    await expect(vault).toContainText(`ID: ${vaultId}`);

    const restoredContext = await browser.newContext();
    const restoredPage = await restoredContext.newPage();
    await restoredPage.addInitScript(() => {
      let keys: string[] = [];
      window.addEventListener(
        "storage",
        (event) => {
          if (event.key && keys.includes(event.key)) {
            event.stopImmediatePropagation();
            document.documentElement.setAttribute("data-delayed-storage", event.key);
          }
        },
        true
      );
      window.addEventListener("hold-sync-notifications", (event) => {
        keys = (event as CustomEvent<string[]>).detail;
      });
    });
    const restoredSession = await passwordManagerSignin(
      restoredPage,
      { origin: pm, idp, storage, username, password },
      false,
      false
    );
    const restoreFixture = "/src/test/restore-browser-fixture.ts";
    const restoreState = (page: Page) =>
      page.evaluate(async (fixture) => (await import(fixture)).localRestoreState(), restoreFixture);
    const remoteRead = await owner.exchange(pmSession, "storage:sync", "read");
    const remoteRevision = () =>
      restoredPage.evaluate(
        async ({ fixture, storage, resourceId, remoteRead }) =>
          (await import(fixture)).remoteRevision(storage, resourceId, remoteRead),
        { fixture: restoreFixture, storage, resourceId, remoteRead }
      );
    const beforeRestore = await remoteRevision();
    const restoreSocketUrl = `${storage.replace(/^https/, "wss")}/sync/ws`;
    const restoreSockets: string[] = [];
    restoredPage.on("websocket", (socket) => {
      if (socket.url() === restoreSocketUrl) restoreSockets.push(socket.url());
    });
    const review = restoredPage.getByRole("region", {
      name: "Confirm remote database restore",
    });
    await findRemote(restoredPage).click();
    await expect(review).toContainText("Password Manager local database");
    await expect(review).toContainText(storage);
    await expect(review).not.toContainText(resourceId);
    await expect(review.getByRole("textbox")).toHaveCount(0);
    expect(restoreSockets).toEqual([]);
    await review.getByRole("button", { name: "Cancel restore" }).click();
    await expect(review).toHaveCount(0);
    expect(restoreSockets).toEqual([]);

    await restoredPage.route(lookup, (route) => route.abort(), { times: 1 });
    await findRemote(restoredPage).click();
    await expect(restoredPage.getByRole("alert")).toBeVisible();
    await expect(review).toHaveCount(0);
    expect(restoreSockets).toEqual([]);
    expect(await restoreState(restoredPage)).toEqual({
      pristine: true,
      bound: false,
    });

    const selectionUrl = `${device}/devices/${deviceId}/selection/${applicationId}/database/${resourceId}`;
    const removed = await owner.call(selectionUrl, pmDevice, "DELETE");
    expect(removed.status, removed.body).toBe(204);
    await findRemote(restoredPage).click();
    await confirmRestore(restoredPage).click();
    await expect(restoredPage.getByRole("alert")).toContainText(
      "Storage did not authorize restore"
    );
    expect(restoreSockets).toHaveLength(1);
    expect(await restoreState(restoredPage)).toEqual({
      pristine: true,
      bound: false,
    });
    expect((await select()).status).toBe(204);

    await rejectNextBindingWrite(restoredPage);
    await confirmRestore(restoredPage).click();
    await expect(restoredPage.getByRole("alert")).toBeVisible();
    expect(restoreSockets).toHaveLength(2);
    expect(await restoreState(restoredPage)).toEqual({
      pristine: true,
      bound: false,
    });

    await confirmRestore(restoredPage).click();
    const restoredVault = restoredPage.getByRole("button", {
      name: new RegExp(localVault),
    });
    await expect(restoredVault).toContainText(`ID: ${vaultId}`);
    const binding = restoredPage.getByText("Linked to Storage.", {
      exact: true,
    });
    await expect(binding).toBeVisible();
    expect(restoreSockets).toHaveLength(3);
    await restoredPage.reload();
    await expect(binding).toBeVisible();
    await expect(restoredVault).toHaveCount(1);
    expect(restoreSockets).toHaveLength(3);
    expect(await remoteRevision()).toBe(beforeRestore);

    await test.step("retain a schema deletion made after restore review", async () => {
      const context = await browser.newContext({
        storageState: await restoredContext.storageState(),
      });
      try {
        const changed = await context.newPage();
        await changed.goto(pm);
        await findRemote(changed).click();
        await expect(confirmRestore(changed)).toBeVisible();
        let hold: (() => Promise<void>) | undefined;
        await changed.route(`${idp}/oauth2/token`, (route) => {
          if (route.request().postData()?.includes("storage%3Async")) {
            hold = () => route.continue();
            return;
          }
          return route.continue();
        });
        const sockets: string[] = [];
        changed.on("websocket", (socket) => {
          if (socket.url() === restoreSocketUrl) sockets.push(socket.url());
        });
        await confirmRestore(changed).click();
        await expect.poll(() => !!hold).toBe(true);
        await changed.evaluate(
          async (fixture) => (await import(fixture)).retainDroppedSchema(),
          restoreFixture
        );
        expect(await restoreState(changed)).toEqual({
          pristine: false,
          bound: false,
        });
        await hold?.();
        await expect(changed.getByRole("alert")).toContainText("this browser has local history");
        expect(sockets).toHaveLength(1);
        expect(await restoreState(changed)).toEqual({
          pristine: false,
          bound: false,
        });
      } finally {
        await context.close();
      }
    });
    const offline = `${base}/**`;
    await restoredPage.route(offline, (route) => route.abort());
    await restoredPage.reload();
    await restoredVault.click();
    await restoredPage.getByLabel("Master password", { exact: true }).fill(masterPassword);
    await restoredPage.getByRole("button", { name: "Unlock", exact: true }).click();
    await restoredPage.getByRole("button", { name: localRecord, exact: true }).click();
    await restoredPage
      .getByRole("region", { name: "Item details" })
      .getByRole("button", { name: "Edit", exact: true })
      .click();
    await expect(restoredPage.getByLabel("Notes", { exact: true })).toHaveValue(localSecret);
    await restoredPage
      .getByRole("textbox", { name: "Name", exact: true })
      .fill("Edited restored vault offline");
    await restoredPage.getByRole("button", { name: "Save changes" }).click();
    await expect(
      restoredPage.getByRole("button", {
        name: "Edited restored vault offline",
        exact: true,
      })
    ).toBeVisible();
    expect(await databases()).toEqual(catalogWithDuplicateName);
    expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(saved.body));

    await restoredPage.getByRole("button", { name: "Lock vault" }).click();
    await restoredPage.unroute(offline);
    await restoredPage.reload();
    await expect(binding).toBeVisible();
    const deselected = await owner.call(
      `${device}/devices/${deviceId}/selection/${applicationId}/database/${resourceId}`,
      pmDevice,
      "DELETE"
    );
    expect(deselected.status, deselected.body).toBe(204);
    const sync = restoredPage.getByRole("button", {
      name: "Sync now",
      exact: true,
    });
    await reattach(restoredPage).click();
    await expect(restoredPage.getByRole("alert")).toContainText("Your changes stay local");
    expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(saved.body));

    // Keep the exchange on a real server but hold client messages to test cancellation.
    const socketUrl = `${base.replace(/^http/, "ws")}/storage/sync/ws`;
    const holds: { started: boolean; closed: boolean }[] = [];
    function holdNextExchange() {
      const hold = { started: false, closed: false };
      holds.push(hold);
      return hold;
    }
    let socketCount = 0;
    const delayedFrames: ("attach" | "history")[] = [];
    let releaseFrame: (() => void) | undefined;
    function releaseDelayedFrame() {
      if (!releaseFrame) throw new Error("No delayed sync frame");
      releaseFrame();
      releaseFrame = undefined;
    }
    let historyFrames = 0;
    await restoredPage.routeWebSocket(socketUrl, (socket) => {
      socketCount++;
      const server = socket.connectToServer();
      const delayed = delayedFrames.shift();
      if (delayed) {
        const tag = (message: string | Buffer) =>
          typeof message === "string"
            ? undefined
            : unframe(new Uint8Array(message).buffer, MAX_FRAME_BYTES)[0];
        server.onMessage((message) => {
          if (!releaseFrame && tag(message) === (delayed === "attach" ? 2 : 3))
            releaseFrame = () => socket.send(message);
          else socket.send(message);
        });
        socket.onMessage((message) => {
          if (tag(message) === 3) historyFrames++;
          server.send(message);
        });
        return;
      }
      const hold = holds.shift();
      if (hold) {
        socket.onMessage(() => {
          hold.started = true;
        });
        socket.onClose(() => {
          hold.closed = true;
          void server.close();
        });
      }
    });
    expect((await select()).status).toBe(204);
    const detachedExchange = holdNextExchange();
    await sync.click();
    await expect.poll(() => detachedExchange.started).toBe(true);
    await restoredPage.getByRole("button", { name: "Detach sync" }).click();
    await expect.poll(() => detachedExchange.closed).toBe(true);
    await expect(restoredPage.getByRole("button", { name: "Reattach sync" })).toBeVisible();
    await restoredPage.reload();
    await expect(binding).toBeVisible();
    await expect(sync).toHaveCount(0);
    expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(saved.body));
    await reattach(restoredPage).click();
    await expect(complete(restoredPage)).toBeVisible();
    const afterReconnect = await remote();
    expect(JSON.parse(afterReconnect.body)).not.toEqual(JSON.parse(saved.body));
    const editRestoredNote = async (notes: string) => {
      await restoredVault.click();
      await restoredPage.getByLabel("Master password", { exact: true }).fill(masterPassword);
      await restoredPage.getByRole("button", { name: "Unlock", exact: true }).click();
      await restoredPage.getByRole("button", { name: "Edited restored vault offline" }).click();
      await restoredPage
        .getByRole("region", { name: "Item details" })
        .getByRole("button", { name: "Edit", exact: true })
        .click();
      await restoredPage.getByLabel("Notes", { exact: true }).fill(notes);
      await restoredPage.getByRole("button", { name: "Save changes" }).click();
      await expect(restoredPage.getByRole("button", { name: "Save changes" })).toHaveCount(0);
      await restoredPage.getByRole("button", { name: "Lock vault" }).click();
    };
    const changedNote = "Encrypted automatically after a vault edit";
    await editRestoredNote(changedNote);
    await expect.poll(async () => (await remote()).body).not.toBe(afterReconnect.body);
    await expect(complete(restoredPage)).toBeVisible();
    const changedRemote = await remote();
    expect(changedRemote.body).not.toContain(changedNote);
    expect(changedRemote.status, changedRemote.body).toBe(200);
    expect(JSON.parse(changedRemote.body)).not.toEqual(JSON.parse(saved.body));
    expect(changedRemote.body).not.toContain("Edited restored vault offline");
    expect(await databases()).toEqual(catalogWithDuplicateName);

    const tokenKey = await restoredPage.evaluate((token) => {
      const key = Object.keys(localStorage).find((entry) =>
        localStorage.getItem(entry)?.includes(token)
      );
      if (!key) throw new Error("Missing signed-in session");
      return key;
    }, restoredSession.accessToken);
    const attachmentKey = `password-manager-v1:storage-binding:attached:${JSON.parse(receipt).binding.namespace}`;
    const editor = await restoredContext.newPage();
    await editor.goto(pm);
    await expect(editor.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
    const setStored = (key: string, value: string | null) =>
      editor.evaluate(
        ([key, value]) => {
          if (value === null) localStorage.removeItem(key);
          else localStorage.setItem(key, value);
        },
        [key, value] as const
      );
    const savedPermission = await editor.evaluate(
      (key) => localStorage.getItem(key),
      attachmentKey
    );
    const login = await editor.evaluate((key) => localStorage.getItem(key), tokenKey);
    expect(savedPermission).not.toBeNull();
    expect(login).not.toBeNull();

    const secondUser = "second@setup.test";
    const idpAdmin = await owner.exchange(operator, idp);
    await owner.json(`${idp}/users`, idpAdmin, "POST", {
      name: "Second User",
      email: secondUser,
      password,
    });
    const clientKey = tokenKey.replace(/:response$/, ":client");
    const clientRegistration = await editor.evaluate((key) => localStorage.getItem(key), clientKey);
    if (!clientRegistration) throw new Error("Missing Password Manager client registration");
    const secondPage = await browser.newPage({
      storageState: {
        cookies: [],
        origins: [
          {
            origin: pm,
            localStorage: [{ name: clientKey, value: clientRegistration }],
          },
        ],
      },
    });
    let secondAccessToken: string;
    let secondLogin: string;
    try {
      const secondSession = await passwordManagerSignin(
        secondPage,
        { origin: pm, idp, storage, username: secondUser, password },
        false,
        false,
        restoredSession.clientId
      );
      const secondIdentity = await owner.json<{ sub: string }>(
        `${idp}/userinfo`,
        secondSession.accessToken
      );
      expect(secondIdentity.sub).not.toBe(user.sub);
      const stored = await secondPage.evaluate((key) => localStorage.getItem(key), tokenKey);
      if (!stored) throw new Error("Missing second User login");
      expect(stored).toContain(secondSession.accessToken);
      secondLogin = stored;
      secondAccessToken = secondSession.accessToken;
    } finally {
      await secondPage.close();
    }

    // Hold the actual Storage token response. The active tab must read the new login state
    // without relying on delivery of a storage event or detach broadcast.
    await restoredPage.evaluate((tokenEndpoint) => {
      const fetchToken = window.fetch;
      window.fetch = async (input, init) => {
        const response = fetchToken(input, init);
        const url = input instanceof Request ? input.url : String(input);
        if (url !== tokenEndpoint) return response;
        window.fetch = fetchToken;
        const received = await response;
        await new Promise<void>((release) => {
          window.addEventListener("release-sync-token", () => release(), {
            once: true,
          });
          document.documentElement.setAttribute("data-sync-token-status", String(received.status));
        });
        return received;
      };
    }, `${idp}/oauth2/token`);
    const holdNotifications = (keys: string[]) =>
      restoredPage.evaluate((detail) => {
        window.dispatchEvent(new CustomEvent("hold-sync-notifications", { detail }));
      }, keys);
    await holdNotifications([attachmentKey, tokenKey]);
    const beforeDeniedAdmission = socketCount;
    await sync.click();
    try {
      await expect(restoredPage.locator("html")).toHaveAttribute("data-sync-token-status", "200");
      await setStored(tokenKey, secondLogin);
      await expect(restoredPage.locator("html")).toHaveAttribute("data-delayed-storage", tokenKey);
    } finally {
      await restoredPage.evaluate(() => window.dispatchEvent(new Event("release-sync-token")));
    }
    const syncError = restoredPage
      .getByRole("alert")
      .filter({ hasText: "Your changes stay local" });
    await expect(syncError).toBeVisible();
    expect(socketCount).toBe(beforeDeniedAdmission);
    await setStored(tokenKey, login);

    // Now withdraw the stored permission after real attach. No SQL history may leave the stale tab.
    delayedFrames.push("attach");
    await sync.click();
    await expect.poll(() => Boolean(releaseFrame)).toBe(true);
    await setStored(attachmentKey, null);
    await expect(restoredPage.locator("html")).toHaveAttribute(
      "data-delayed-storage",
      attachmentKey
    );
    releaseDelayedFrame();
    await expect(syncError).toBeVisible();
    expect(historyFrames).toBe(0);
    await setStored(attachmentKey, savedPermission);

    // Let the first history frame reach Storage, then fence the next send without an event.
    delayedFrames.push("history");
    await sync.click();
    await expect.poll(() => Boolean(releaseFrame)).toBe(true);
    expect(historyFrames).toBe(1);
    await setStored(tokenKey, secondLogin);
    await expect(restoredPage.locator("html")).toHaveAttribute("data-delayed-storage", tokenKey);
    releaseDelayedFrame();
    await expect(syncError).toBeVisible();
    expect(historyFrames).toBe(1);
    await setStored(tokenKey, login);
    await editor.close();
    await holdNotifications([]);
    await sync.click();
    await expect(complete(restoredPage)).toBeVisible();

    await test.step("fence the old activation before a delayed detach notification", async () => {
      const fresh = await restoredContext.newPage();
      try {
        await fresh.goto(pm);
        await expect(reattach(fresh)).toBeVisible();
        const before = await fresh.evaluate((key) => localStorage.getItem(key), attachmentKey);
        await fresh.evaluate(() => {
          const post = BroadcastChannel.prototype.postMessage;
          BroadcastChannel.prototype.postMessage = function (message) {
            if (!this.name.endsWith(":storage-binding")) return post.call(this, message);
            BroadcastChannel.prototype.postMessage = post;
            const delayed = new BroadcastChannel(this.name);
            const receiver = new BroadcastChannel(this.name);
            receiver.onmessage = () => {
              document.documentElement.setAttribute("data-detach-delivered", "yes");
              receiver.close();
            };
            window.addEventListener(
              "release-detach",
              () => {
                delayed.postMessage(message);
                delayed.close();
              },
              { once: true }
            );
          };
        });
        // Withdraw the current tab's permission using another tab, with delivery delayed.
        await fresh.evaluate(async () => {
          const syncModule = "/src/lib/shared/state/sync.svelte.ts";
          const authModule = "/src/lib/auth/auth.svelte.ts";
          const { authState } = await import(authModule);
          const { syncStateModule } = await import(syncModule);
          await syncStateModule.setDetached(authState.session, true);
        });
        await reattach(fresh).click();
        await expect(complete(fresh)).toBeVisible();
        const after = await fresh.evaluate((key) => localStorage.getItem(key), attachmentKey);
        expect(after).not.toBe(before);
        const staleSockets = socketCount;
        await sync.click();
        await expect(syncError).toBeVisible();
        expect(socketCount).toBe(staleSockets);
        await fresh.evaluate(() => window.dispatchEvent(new Event("release-detach")));
        await expect(reattach(restoredPage)).toBeVisible();
        await expect(fresh.locator("html")).toHaveAttribute("data-detach-delivered", "yes");
        await expect(complete(fresh)).toBeVisible();
        await reattach(restoredPage).click();
        await expect(complete(restoredPage)).toBeVisible();
      } finally {
        await fresh.close();
      }
    });

    // A sign-out in one tab must cancel its exchange and lock another tab's open vault.
    const unlocked = await restoredContext.newPage();
    await unlocked.goto(pm);
    await unlocked.getByRole("button", { name: new RegExp(localVault) }).click();
    await unlocked.getByLabel("Master password", { exact: true }).fill(masterPassword);
    await unlocked.getByRole("button", { name: "Unlock", exact: true }).click();
    await expect(
      unlocked.getByRole("button", { name: "Edited restored vault offline" })
    ).toBeVisible();
    // Delay the native removal notification until the replacement token is already visible.
    await unlocked.evaluate((key) => {
      const captured = new Promise<StorageEvent>((resolve) => {
        function hold(event: StorageEvent) {
          if (event.key !== key || event.newValue !== null) return;
          event.stopImmediatePropagation();
          window.removeEventListener("storage", hold, true);
          resolve(event);
        }
        window.addEventListener("storage", hold, true);
      });
      window.addEventListener(
        "release-token-removal",
        () => {
          void captured.then((event) => window.dispatchEvent(event));
        },
        { once: true }
      );
    }, tokenKey);
    await restoredPage.evaluate((key) => {
      const stored = localStorage.getItem(key);
      if (!stored) throw new Error("Missing signed-in session");
      localStorage.removeItem(key);
      localStorage.setItem(key, stored);
    }, tokenKey);
    await unlocked.evaluate(() => window.dispatchEvent(new Event("release-token-removal")));
    await expect(unlocked).toHaveURL(`${pm}/`);
    await expect(unlocked.getByRole("link", { name: "Sign in to sync" })).toBeVisible();
    await unlocked.reload();
    await unlocked.getByRole("button", { name: new RegExp(localVault) }).click();
    await unlocked.getByLabel("Master password", { exact: true }).fill(masterPassword);
    await unlocked.getByRole("button", { name: "Unlock", exact: true }).click();
    await expect(
      unlocked.getByRole("button", { name: "Edited restored vault offline" })
    ).toBeVisible();
    const signedOutExchange = holdNextExchange();
    await sync.click();
    await expect.poll(() => signedOutExchange.started).toBe(true);
    const attachment = await restoredPage.evaluate(
      (key) => localStorage.getItem(key),
      attachmentKey
    );
    expect(attachment).not.toBeNull();
    await rejectStorageChanges(restoredPage, [attachmentKey]);
    await restoredPage.evaluate(() => {
      IDBFactory.prototype.open = () => {
        throw new DOMException("Injected database failure", "InvalidStateError");
      };
    });
    await restoredPage.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect.poll(() => signedOutExchange.closed).toBe(true);
    expect(await restoredPage.evaluate((key) => localStorage.getItem(key), tokenKey)).toBeNull();
    expect(await restoredPage.evaluate((key) => localStorage.getItem(key), attachmentKey)).toBe(
      attachment
    );
    await restoredPage.reload();
    await expect(restoredPage.getByRole("link", { name: "Sign in to sync" })).toBeVisible();
    await expect(unlocked).toHaveURL(`${pm}/`);
    await expect(unlocked.getByRole("button", { name: new RegExp(localVault) })).toBeVisible();
    expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(changedRemote.body));

    await restoredPage.getByRole("link", { name: "Sign in to sync" }).click();
    await restoredPage.getByRole("button", { name: "Sign in with IdP" }).click();
    await expect(restoredPage).toHaveURL(`${pm}/`);
    await expect(binding).toBeVisible();
    await expect(restoredPage.getByRole("button", { name: "Reattach sync" })).toBeVisible();
    await expect(sync).toHaveCount(0);
    await reattach(restoredPage).click();
    await expect(complete(restoredPage)).toBeVisible();
    // Old permission formats also keep the destination but require explicit reattachment.
    await restoredPage.evaluate((key) => {
      const permission = JSON.parse(localStorage.getItem(key) ?? "null");
      localStorage.setItem(key, permission[2]);
    }, attachmentKey);
    await restoredPage.reload();
    await expect(binding).toBeVisible();
    await expect(sync).toHaveCount(0);
    await reattach(restoredPage).click();
    await expect(complete(restoredPage)).toBeVisible();

    // Failed credential cleanup stops sync here, but cannot make sign-out durable.
    await rejectStorageChanges(restoredPage, "all");
    await restoredPage.evaluate(() => {
      const transaction = IDBDatabase.prototype.transaction;
      IDBDatabase.prototype.transaction = function (...args) {
        if (args[1] === "readwrite")
          throw new DOMException("Injected database write failure", "QuotaExceededError");
        return transaction.apply(this, args);
      };
    });
    await restoredPage.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(restoredPage.getByRole("alert")).toContainText("Sign-out is incomplete");
    await expect(restoredPage.getByRole("button", { name: "Retry sign-out" })).toBeVisible();
    await expect(restoredPage.getByRole("link", { name: "Sign in to sync" })).toHaveCount(0);
    await expect(sync).toHaveCount(0);
    expect(
      await restoredPage.evaluate((key) => localStorage.getItem(key), tokenKey)
    ).not.toBeNull();
    const reloadSockets: string[] = [];
    restoredPage.on("websocket", (socket) => reloadSockets.push(socket.url()));
    await restoredPage.reload();
    await expect(reattach(restoredPage)).toBeVisible();
    expect(
      await restoredPage.evaluate((key) => localStorage.getItem(key), attachmentKey)
    ).not.toBeNull();
    await editRestoredNote("Still local after failed sign-out and reload");
    await expect(reattach(restoredPage)).toBeVisible();
    expect(reloadSockets).not.toContain(socketUrl);
    expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(changedRemote.body));

    // Sign-out must finish while another tab still holds the binding lock.
    await unlocked.evaluate(
      () =>
        new Promise<void>((acquired) => {
          void navigator.locks.request(
            "password-manager-v1:storage-binding",
            () =>
              new Promise<void>((release) => {
                window.addEventListener("release-binding-lock", () => release(), { once: true });
                acquired();
              })
          );
        })
    );
    await restoredPage.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(restoredPage.getByRole("link", { name: "Sign in to sync" })).toBeVisible();
    expect(await restoredPage.evaluate((key) => localStorage.getItem(key), tokenKey)).toBeNull();
    await unlocked.evaluate(() => window.dispatchEvent(new Event("release-binding-lock")));

    await restoredPage.getByRole("link", { name: "Sign in to sync" }).click();
    await restoredPage.getByRole("button", { name: "Sign in with IdP" }).click();
    await expect(binding).toBeVisible();
    await expect(restoredPage.getByRole("button", { name: "Reattach sync" })).toBeVisible();
    await expect(sync).toHaveCount(0);
    await restoredPage.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(restoredPage.getByRole("link", { name: "Sign in to sync" })).toBeVisible();

    // Recreate the pending-save state with the real receipt from the original login.
    await pmPage.clock.setFixedTime(Date.now());
    await pmPage.evaluate(
      async ({ receiptKey, receipt }) => {
        const fixture = "/src/test/binding-browser-fixture.ts";
        await (await import(fixture)).removeCompetingBinding();
        const invalid = JSON.parse(receipt);
        invalid.clientId = undefined;
        localStorage.setItem(receiptKey, JSON.stringify(invalid));
      },
      { receiptKey, receipt }
    );
    await pmPage.reload();
    await expect(pmPage.getByRole("alert")).toContainText("Invalid upload receipt");
    await expect(connect).toHaveCount(0);
    await expect(retrySave).toHaveCount(0);
    expect(await pmPage.evaluate((key) => localStorage.getItem(key), receiptKey)).not.toBeNull();
    await pmPage.evaluate(({ receiptKey, receipt }) => localStorage.setItem(receiptKey, receipt), {
      receiptKey,
      receipt,
    });
    await pmPage.reload();
    await expect(retrySave).toBeVisible();
    await rejectStorageChanges(pmPage, [receiptKey]);
    await pmPage.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(pmPage.getByRole("link", { name: "Sign in to sync" })).toBeVisible();
    expect(await pmPage.evaluate((key) => localStorage.getItem(key), receiptKey)).toBe(receipt);
    // The IdP session is still for the same User; this is a fresh Password Manager login.
    await pmPage.getByRole("link", { name: "Sign in to sync" }).click();
    await pmPage.getByRole("button", { name: "Sign in with IdP" }).click();
    await expect(connect).toBeVisible();
    await expect(retrySave).toHaveCount(0);
    await pmPage.reload();
    await expect(connect).toBeVisible();
    await expect(retrySave).toHaveCount(0);
    expect(await pmPage.evaluate((key) => localStorage.getItem(key), receiptKey)).toBe(receipt);
    expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(changedRemote.body));

    const storageWrites: string[] = [];
    restoredPage.on("request", (request) => {
      if (request.url().startsWith(`${storage}/`) && !["GET", "OPTIONS"].includes(request.method()))
        storageWrites.push(request.method());
    });
    restoredPage.on("websocket", (socket) => {
      if (socket.url() === socketUrl) storageWrites.push("sync");
    });
    // Restore the second User's real IdP login in the profile that owns the first User's vault.
    await restoredPage.evaluate(([key, value]) => localStorage.setItem(key, value), [
      tokenKey,
      secondLogin,
    ] as const);
    await restoredPage.reload();
    await expect(
      restoredPage.getByText("This database is linked to another account", {
        exact: false,
      })
    ).toBeVisible();
    await expect(sync).toHaveCount(0);
    await expect(binding).toHaveCount(0);
    await expect(restoredVault).toContainText(`ID: ${vaultId}`);
    const differentRead = await owner.exchange(
      { accessToken: secondAccessToken, clientId: restoredSession.clientId },
      "storage:databases",
      "read"
    );
    expect((await owner.call(`${storage}/databases`, differentRead)).status).toBe(401);
    await restoredVault.click();
    await restoredPage.getByLabel("Master password", { exact: true }).fill(masterPassword);
    await restoredPage.getByRole("button", { name: "Unlock", exact: true }).click();
    await expect(
      restoredPage.getByRole("button", {
        name: "Edited restored vault offline",
      })
    ).toBeVisible();
    expect(storageWrites).toEqual([]);
    expect(await databases()).toEqual(catalogWithDuplicateName);
    expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(changedRemote.body));

    await test.step("resolve interrupted independent database merges before giving fresh consent", async () => {
      const independentContext = await browser.newContext();
      try {
        const independent = await independentContext.newPage();
        const name = "Independent local vault";
        const note = "Independent encrypted note";
        const secret = "Independent note changed after inspection";
        const independentPassword = "independent master password";
        await independent.goto(pm);
        await independent.getByRole("button", { name: "Create new vault" }).click();
        await independent.getByLabel("Vault name").fill(name);
        await independent.getByLabel("Master password", { exact: true }).fill(independentPassword);
        await independent.getByLabel("Confirm password").fill(independentPassword);
        await independent.getByRole("button", { name: "Create vault", exact: true }).click();
        await expect(independent).toHaveURL(`${pm}/vault`);
        await independent.getByRole("button", { name: "New item", exact: true }).click();
        await independent.getByRole("menuitem", { name: "New secure note" }).click();
        await independent.getByRole("textbox", { name: "Name", exact: true }).fill(note);
        await independent
          .getByLabel("Notes", { exact: true })
          .fill("Independent note before inspection");
        await independent.getByRole("button", { name: "Create item" }).click();
        await expect(independent.getByRole("button", { name: note, exact: true })).toBeVisible();
        const deletedNote = "Deleted independent encrypted note";
        await independent.getByRole("button", { name: "New item", exact: true }).click();
        await independent.getByRole("menuitem", { name: "New secure note" }).click();
        await independent.getByRole("textbox", { name: "Name", exact: true }).fill(deletedNote);
        await independent.getByLabel("Notes", { exact: true }).fill("Discarded encrypted text");
        await independent.getByRole("button", { name: "Create item" }).click();
        await expect(
          independent.getByRole("button", { name: deletedNote, exact: true })
        ).toBeVisible();
        const deletedId = await independent.evaluate(async () => {
          const module = "/src/lib/vault/storage/shared-database.ts";
          const db = await (await import(module)).openSharedDatabase();
          const client = db.client();
          try {
            const [result] = await client.executeRaw(
              "SELECT id FROM secrets ORDER BY created_at DESC"
            );
            return result.rows[0][0].value;
          } finally {
            client.close();
            db.close();
          }
        });
        const deletedRow = independent.getByRole("listitem").filter({
          has: independent.getByText(deletedNote, { exact: true }),
        });
        await deletedRow.getByRole("button", { name: /^(Delete|Move to Trash)(: .+)?$/ }).click();
        await independent
          .getByRole("dialog", { name: "Move to Trash?" })
          .getByRole("button", { name: /^(Confirm delete|Move to Trash)$/ })
          .click();
        await independent.getByRole("button", { name: "Trash", exact: true }).click();
        await deletedRow.getByRole("button", { name: /^Delete permanently/ }).click();
        await independent
          .getByRole("dialog", { name: "Delete permanently?" })
          .getByRole("button", { name: "Delete permanently", exact: true })
          .click();
        await expect(independent.getByText("Permanently deleted.", { exact: true })).toBeVisible();
        await independent.getByRole("button", { name: "Lock vault" }).click();
        const local = independent.getByRole("button", {
          name: new RegExp(name),
        });
        const original = await local.innerText();
        const localData = () =>
          independent.evaluate(async () => {
            const module = "/src/lib/vault/storage/shared-database.ts";
            const db = await (await import(module)).openSharedDatabase();
            const client = db.client();
            try {
              const [result] = await client.executeRaw(
                "SELECT vault_id, ciphertext, nonce FROM secrets ORDER BY vault_id"
              );
              const [items] = await client.executeRaw("SELECT id FROM secrets");
              return {
                rows: result.rows,
                items: items.rows,
                bound: !!(await db.initialRestoreTag()),
              };
            } finally {
              client.close();
              db.close();
            }
          });
        const before = await localData();
        expect(before.rows).toHaveLength(1);
        expect(before.bound).toBe(false);
        expect(JSON.stringify(before.items)).not.toContain(deletedId);
        await passwordManagerSignin(
          independent,
          { origin: pm, idp, storage, username, password },
          false,
          false
        );
        await independent.getByRole("button", { name: "Connect local database" }).click();
        await independent.getByRole("button", { name: "Confirm and upload" }).click();
        await expect(independent.getByRole("alert")).toContainText("First upload was not started");

        const compareAttempts: string[] = [];
        const receiptChecks: string[] = [];
        const resolutions: string[] = [];
        const attachIntents: number[] = [];
        let droppedReceipt = false;
        await independent.routeWebSocket("**/storage/sync/ws", (socket) => {
          const server = socket.connectToServer();
          let frames = 0;
          socket.onMessage((message) => {
            const tag = typeof message === "string" ? -1 : (message[6] ?? -1);
            if (++frames === 2) attachIntents.push(tag);
            if (typeof message !== "string" && (tag === 11 || tag === 13 || tag === 15)) {
              // The exact Resource UUID and publication tuple, without the bearer token.
              const store = message.subarray(8, 24).toString("hex");
              const tuple = message.subarray(-85, -4).toString("hex");
              (tag === 11 ? compareAttempts : tag === 13 ? receiptChecks : resolutions).push(
                `${store}:${tuple}`
              );
              if (tag === 11 && compareAttempts.length <= 2) {
                // Lose the connection before Storage receives either compare request.
                socket.close();
                return;
              }
            }
            server.send(message);
          });
          server.onMessage((message) => {
            if (!droppedReceipt && typeof message !== "string" && message[6] === 12) {
              droppedReceipt = true;
              socket.close();
            } else socket.send(message);
          });
        });
        const prompt = independent.getByRole("region", {
          name: "Confirm database merge",
        });
        const approve = prompt.getByRole("button", {
          name: "Approve and merge",
        });
        const retryMerge = independent.getByRole("button", {
          name: "Retry pending merge",
        });
        const reviewMerge = independent.getByRole("button", {
          name: "Cancel or archive pending merge",
        });
        const pendingKey = "password-manager-v1:storage-binding:pending-merge";
        const remoteVault = independent.getByRole("button", {
          name: new RegExp(localVault),
        });
        const priorRemote = await remoteRevision();
        await findRemote(independent).click();
        for (const field of [
          idp,
          user.sub,
          pm,
          storage,
          "Password Manager local database",
          "entire local and remote databases",
        ])
          await expect(prompt).toContainText(field);
        await expect(prompt).not.toContainText(resourceId);
        await expect(prompt.getByRole("textbox")).toHaveCount(0);
        await expect(confirmRestore(independent)).toHaveCount(0);
        await prompt.getByRole("button", { name: "Decline merge" }).click();
        await expect(prompt).toHaveCount(0);
        await expect(local).toHaveText(original);
        await expect(remoteVault).toHaveCount(0);
        expect(attachIntents).toEqual([9]);
        expect(await remoteRevision()).toBe(priorRemote);
        expect(await localData()).toEqual(before);
        expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(changedRemote.body));

        await findRemote(independent).click();
        await expect(approve).toBeVisible();
        const editor = await independentContext.newPage();
        try {
          await editor.goto(pm);
          await editor.getByRole("button", { name: new RegExp(name) }).click();
          await editor.getByLabel("Master password", { exact: true }).fill(independentPassword);
          await editor.getByRole("button", { name: "Unlock", exact: true }).click();
          await editor.getByRole("button", { name: note, exact: true }).click();
          await editor
            .getByRole("region", { name: "Item details" })
            .getByRole("button", { name: "Edit", exact: true })
            .click();
          await editor.getByLabel("Notes", { exact: true }).fill(secret);
          await editor.getByRole("button", { name: "Save changes" }).click();
          await expect(editor).toHaveURL(`${pm}/vault`);
        } finally {
          await editor.close();
        }
        const edited = await localData();
        expect(edited.rows).not.toEqual(before.rows);
        await approve.click();
        await expect(independent.getByRole("alert")).toContainText("Local history changed");
        expect(compareAttempts).toHaveLength(0);
        expect(await localData()).toEqual(edited);
        expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(changedRemote.body));

        await findRemote(independent).click();
        await expect(approve).toBeVisible();
        const write = await owner.exchange(pmSession, "storage:databases", "write");
        const changeRemote = await owner.call(`${resource}/sql`, write, "POST", {
          statements: [
            {
              sql: "UPDATE vaults SET name = ? WHERE id = ?",
              params: [
                { type: "text", value: `${localVault} on Storage` },
                { type: "text", value: vaultId },
              ],
            },
          ],
        });
        expect(changeRemote.status, changeRemote.body).toBe(200);
        await approve.click();
        await expect(independent.getByRole("alert")).toContainText("Remote history changed");
        expect(compareAttempts).toHaveLength(0);
        expect(await localData()).toEqual(edited);
        expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(changedRemote.body));

        const pending = (key = pendingKey) =>
          independent.evaluate((key) => JSON.parse(localStorage.getItem(key) ?? "null"), key);
        const expectArchived = async (operation: Awaited<ReturnType<typeof pending>>) => {
          expect(await pending()).toBeNull();
          expect(await pending(`${pendingKey}:${operation.operation}`)).toEqual(operation);
          expect(operation).not.toHaveProperty("version");
        };
        const approveNew = async () => {
          await findRemote(independent).click();
          await approve.click();
        };
        const renameVault = (from: string, to: string) =>
          independent.evaluate(
            async ({ name, renamed }) => {
              const module = "/src/lib/vault/storage/shared-database.ts";
              const db = await (await import(module)).openSharedDatabase();
              const client = db.client();
              try {
                await client.executeRaw("UPDATE vaults SET name = ? WHERE name = ?", [
                  { type: "text", value: renamed },
                  { type: "text", value: name },
                ]);
              } finally {
                client.close();
                db.close();
              }
            },
            { name: from, renamed: to }
          );

        await approveNew();
        await expect(retryMerge).toBeVisible();
        const first = await pending();
        expect(first).toMatchObject({ committed: false });
        const afterCancel = `${name} after cancellation`;
        await renameVault(name, afterCancel);
        await independent.reload();
        await retryMerge.click();
        await expect(independent.getByRole("alert")).toContainText("Local history changed");
        expect(compareAttempts).toHaveLength(1);
        await reviewMerge.click();
        await expect(independent.getByText(/Storage cancelled the old merge/)).toBeVisible();
        await expect(findRemote(independent)).toBeVisible();
        await expectArchived(first);
        await expect(
          independent.getByRole("button", { name: new RegExp(afterCancel) })
        ).toBeVisible();
        expect(await localData()).toEqual(edited);
        expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(changedRemote.body));
        expect(resolutions).toEqual([compareAttempts[0]]);

        await approveNew();
        await expect(retryMerge).toBeVisible();
        const second = await pending();
        expect(second.operation).not.toBe(first.operation);
        const signOut = async () => {
          await independent.getByRole("button", { name: "Sign out", exact: true }).click();
          await expect(independent.getByRole("link", { name: "Sign in to sync" })).toBeVisible();
        };
        const originalClient = await independent.evaluate(
          (key) => localStorage.getItem(key),
          clientKey
        );
        if (!originalClient) throw new Error("Missing independent profile client registration");
        await signOut();
        // Reuse the verified second User login from this Installation, not a seeded session.
        await independent.evaluate(
          (entries) => {
            for (const [key, value] of entries) localStorage.setItem(key, value);
          },
          [
            [clientKey, clientRegistration],
            [tokenKey, secondLogin],
          ] as const
        );
        await independent.reload();
        await expect(
          independent.getByText(/A merge is pending for a different account/)
        ).toBeVisible();
        await expect(reviewMerge).toHaveCount(0);
        await expect(retryMerge).toHaveCount(0);
        expect(await pending()).toEqual(second);
        await signOut();
        await independent.evaluate(([key, value]) => localStorage.setItem(key, value), [
          clientKey,
          originalClient,
        ] as const);
        await independent.reload();
        await independent.getByRole("link", { name: "Sign in to sync" }).click();
        const [newLogin] = await Promise.all([
          independent.waitForResponse(
            (response) =>
              response.url() === `${idp}/oauth2/token` &&
              new URLSearchParams(response.request().postData() ?? "").get("grant_type") ===
                "authorization_code"
          ),
          independent.getByRole("button", { name: "Sign in with IdP" }).click(),
        ]);
        expect(newLogin.ok()).toBe(true);
        await expect(reviewMerge).toBeVisible();
        await expect(retryMerge).toHaveCount(0);
        await expect(findRemote(independent)).toHaveCount(0);
        expect(compareAttempts).toHaveLength(2);
        await reviewMerge.click();
        await expect(independent.getByText(/Storage cancelled the old merge/)).toBeVisible();
        await expect(findRemote(independent)).toBeVisible();
        await expectArchived(second);
        expect(resolutions).toEqual(compareAttempts);
        expect(await localData()).toEqual(edited);
        expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(changedRemote.body));

        await findRemote(independent).click();
        await expect(approve).toBeVisible();
        expect(compareAttempts).toHaveLength(2);
        await approve.click();
        await expect(retryMerge).toBeEnabled();
        await expect.poll(() => droppedReceipt).toBe(true);
        expect(await localData()).toEqual(edited);
        const merged = await remote();
        expect(merged.status, merged.body).toBe(200);
        const localRow = edited.rows[0];
        const remoteRows = JSON.parse(changedRemote.body).results[1].rows;
        expect(JSON.parse(merged.body).results[1].rows).toEqual(
          expect.arrayContaining([localRow, ...remoteRows])
        );
        expect(JSON.parse(merged.body).results[1].rows).toHaveLength(1 + remoteRows.length);
        for (const plaintext of [note, secret, independentPassword])
          expect(merged.body).not.toContain(plaintext);

        // An edit after remote publication must survive even though the reply was lost.
        const renamed = `${name} after publication`;
        await renameVault(afterCancel, renamed);
        await independent.reload();
        await retryMerge.click();
        await expect(independent.getByRole("alert")).toContainText(
          "Storage committed the merge, but this browser changed"
        );
        await expect(independent.getByRole("button", { name: new RegExp(renamed) })).toBeVisible();
        expect(await localData()).toEqual(edited);
        const oldOperation = await independent.evaluate(
          (key) => JSON.parse(localStorage.getItem(key) ?? "null"),
          pendingKey
        );
        expect(oldOperation.committed).toBe(true);
        await reviewMerge.click();
        await expect(findRemote(independent)).toBeVisible();
        await expect(
          independent.getByText(/Storage already committed the old merge/)
        ).toBeVisible();
        await expectArchived(oldOperation);
        expect(await localData()).toEqual(edited);
        await findRemote(independent).click();
        await expect(approve).toBeVisible();
        expect(compareAttempts).toHaveLength(3);
        expect(receiptChecks).toEqual([compareAttempts[0], compareAttempts[2]]);
        expect(resolutions).toEqual(compareAttempts);
        expect(
          compareAttempts.every((tuple) => tuple.startsWith(`${resourceId.replaceAll("-", "")}:`))
        ).toBe(true);
        await rejectNextBindingWrite(independent, "password-manager-v1");
        await approve.click();
        await expect(independent.getByRole("alert")).toContainText("the local merge was not saved");
        expect(await localData()).toEqual(edited);
        expect((await pending()).committed).toBe(true);
        await independent.reload();
        await retryMerge.click();
        const linked = independent.getByText("Linked to Storage.", {
          exact: true,
        });
        await expect(linked).toHaveCount(1);
        expect(compareAttempts).toHaveLength(4);
        expect(new Set(compareAttempts).size).toBe(4);
        expect(receiptChecks).toEqual([compareAttempts[0], compareAttempts[2], compareAttempts[3]]);
        await expect(independent.getByText(/Sync is detached in this tab/)).toBeVisible();
        expect(await databases()).toEqual(catalogWithDuplicateName);
        expect(JSON.parse((await remote()).body)).toEqual(JSON.parse(merged.body));
        expect(
          JSON.parse(
            (
              await query(
                "SELECT name FROM vaults WHERE name = 'Independent local vault after publication'"
              )
            ).body
          ).results[0].rows
        ).toEqual([[{ type: "text", value: renamed }]]);
        await independent.reload();
        await expect(linked).toHaveCount(1);
        await expect(findRemote(independent)).toHaveCount(0);
        const reopened = await localData();
        expect(reopened.bound).toBe(true);
        expect(JSON.stringify(reopened.items)).not.toContain(deletedId);
        const deletedOnStorage = await query(`SELECT id FROM secrets WHERE id = '${deletedId}'`);
        expect(deletedOnStorage.status, deletedOnStorage.body).toBe(200);
        expect(JSON.parse(deletedOnStorage.body).results[0].rows).toEqual([]);
        expect(reopened.rows).toHaveLength(1 + remoteRows.length);
        expect(reopened.rows).toEqual(expect.arrayContaining([localRow, ...remoteRows]));
        for (const [button, pwd, title, body] of [
          [local, independentPassword, note, secret],
          [remoteVault, masterPassword, "Edited restored vault offline", changedNote],
        ] as const) {
          await button.click();
          await independent.getByLabel("Master password", { exact: true }).fill(pwd);
          await independent.getByRole("button", { name: "Unlock", exact: true }).click();
          await independent.getByRole("button", { name: title, exact: true }).click();
          await independent
            .getByRole("region", { name: "Item details" })
            .getByRole("button", { name: "Edit", exact: true })
            .click();
          await expect(independent.getByLabel("Notes", { exact: true })).toHaveValue(body);
          await independent.getByRole("button", { name: "Lock vault" }).click();
        }
        expect(attachIntents.every((tag) => [9, 11, 13, 15].includes(tag))).toBe(true);
        await reattach(independent).click();
        await expect(complete(independent)).toBeVisible();
        await expect(linked).toHaveCount(1);
        await expect(prompt).toHaveCount(0);
        expect(compareAttempts).toHaveLength(4);
        expect(await databases()).toEqual(catalogWithDuplicateName);
      } finally {
        await independentContext.close();
      }
    });

    const sdkPage = await browser.newPage();
    await sdkPage.goto(pm);
    try {
      const token = await owner.exchange(pmSession, "storage:sync", ["read", "write"]);
      await verifyCommitDrivenSql(sdkPage, { storage, storeId: resourceId, token }, () =>
        query("SELECT id FROM sdk_commit_probe ORDER BY id")
      );
    } finally {
      await sdkPage.close();
    }

    await test.step("reject incompatible history at the exact creation key", async () => {
      const context = await browser.newContext();
      try {
        const fresh = await context.newPage();
        await passwordManagerSignin(
          fresh,
          { origin: pm, idp, storage, username, password },
          false,
          false
        );
        expect(await owner.json<{ id: string }>(lookup, read)).toMatchObject({
          id: resourceId,
        });
        const revision = () =>
          fresh.evaluate(
            async ({ fixture, storage, resourceId, remoteRead }) =>
              (await import(fixture)).remoteRevision(storage, resourceId, remoteRead),
            { fixture: restoreFixture, storage, resourceId, remoteRead }
          );
        const before = await revision();
        await findRemote(fresh).click();
        await confirmRestore(fresh).click();
        // The SDK commit probe above left a table outside the Password Manager policy.
        await expect(fresh.getByRole("alert")).toContainText(
          "History tables do not match record policy"
        );
        expect(await restoreState(fresh)).toEqual({
          pristine: true,
          bound: false,
        });
        expect(await revision()).toBe(before);
        expect(await databases()).toEqual(catalogWithDuplicateName);
      } finally {
        await context.close();
      }
    });

    await pmPage.route(`${base}/**`, (route) => route.abort());
    await pmPage.reload();
    await expect(vault).toContainText(`ID: ${vaultId}`);
    await vault.click();
    await pmPage.getByLabel("Master password", { exact: true }).fill(masterPassword);
    await pmPage.getByRole("button", { name: "Unlock", exact: true }).click();
    await pmPage.getByRole("button", { name: localRecord, exact: true }).click();
    await pmPage
      .getByRole("region", { name: "Item details" })
      .getByRole("button", { name: "Edit", exact: true })
      .click();
    await expect(pmPage.getByLabel("Notes", { exact: true })).toHaveValue(localSecret);
    const changed = "Edited without Storage";
    await pmPage.getByRole("textbox", { name: "Name", exact: true }).fill(changed);
    await pmPage.getByRole("button", { name: "Save changes" }).click();
    await expect(pmPage.getByRole("button", { name: changed, exact: true })).toBeVisible();
  }
);

function api(
  url: string,
  ca: Buffer,
  options: {
    method?: string;
    headers?: Record<string, string>;
    body?: string;
  } = {}
): Promise<{ status: number; origin: string | undefined; body: string }> {
  return new Promise((resolve, reject) => {
    const req = request(
      url,
      { ca, timeout: 5000, method: options.method, headers: options.headers },
      (res) => {
        let body = "";
        res.setEncoding("utf8");
        res.on("data", (chunk: string) => {
          body += chunk;
        });
        res.on("end", () =>
          resolve({
            status: res.statusCode ?? 0,
            origin: res.headers["access-control-allow-origin"],
            body,
          })
        );
        res.on("error", reject);
      }
    );
    req.on("error", reject);
    req.on("timeout", () => req.destroy(new Error(`Timed out: ${url}`)));
    req.end(options.body);
  });
}

function installationOwner(base: string, ca: Buffer) {
  function call(url: string, token: string, method = "GET", body?: object) {
    return api(url, ca, {
      method,
      headers: {
        Authorization: `Bearer ${token}`,
        ...(body && { "Content-Type": "application/json" }),
      },
      ...(body && { body: JSON.stringify(body) }),
    });
  }
  async function json<T>(url: string, token: string, method?: string, body?: object): Promise<T> {
    const response = await call(url, token, method, body);
    expect(response.status, response.body).toBeLessThan(300);
    return JSON.parse(response.body);
  }
  async function exchange(
    session: { clientId: string; accessToken: string },
    resource: string,
    action?: "read" | "write" | ("read" | "write")[]
  ) {
    const response = await api(`${base}/idp/oauth2/token`, ca, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        grant_type: "urn:ietf:params:oauth:grant-type:token-exchange",
        subject_token_type: "urn:ietf:params:oauth:token-type:access_token",
        subject_token: session.accessToken,
        client_id: session.clientId,
        resource,
        ...(action && {
          authorization_details: JSON.stringify([
            {
              type: "storage",
              actions: Array.isArray(action) ? action : [action],
            },
          ]),
        }),
      }).toString(),
    });
    expect(response.status, `Token exchange for ${resource}`).toBe(200);
    return (JSON.parse(response.body) as { access_token: string }).access_token;
  }
  return { call, json, exchange };
}

async function remoteInstallation(node: Awaited<ReturnType<typeof launchNode>>) {
  const { url, data, app, ca, pm } = node;
  const remote = url("remote");
  const ui = url("remote-ui");
  const idp = `${remote}/idp`;
  const device = `${remote}/device`;
  const storage = `${remote}/storage`;
  const application = `${app}/join-fixture`;
  const username = "admin@local.test";
  const password = "password";
  const { E2E_BACKEND_BIN: binary } = process.env;
  node.launch(
    "pnpm",
    [
      "exec",
      "portless",
      "run",
      "--name",
      "remote",
      ...(binary ? [binary] : ["cargo", "run", "--locked", "-p", "unified-server", "--"]),
      "seeded",
      "--data-dir",
      resolve(data, "../remote"),
      "--origin",
      ui,
      "--password-manager-origin",
      pm,
      "--join-origin",
      app,
    ],
    { RUST_MIN_STACK: "67108864" }
  );
  node.launch(
    "pnpm",
    [
      "exec",
      "portless",
      "run",
      "--name",
      "remote-ui",
      "pnpm",
      "--filter",
      "@ofsdk/app",
      "exec",
      "vite",
      "dev",
    ],
    {
      PUBLIC_URL: ui,
      PUBLIC_IDP_BASE_URL: idp,
      PUBLIC_DEVICE_BASE_URL: device,
      PUBLIC_STORAGE_BASE_URL: storage,
      PUBLIC_MANAGEMENT_BASE_URL: `${remote}/management`,
      PUBLIC_OIDC_CLIENT_ID: "01a22309-c40d-7a69-be00-aafa0eda997c",
      PUBLIC_OIDC_APPLICATION_URI: `${ui}/local-login`,
    }
  );
  await node.ready(`${idp}/health`);
  await node.ready(ui);
  async function post(path: string, body: object | URLSearchParams, bearer?: string) {
    const response = await api(path, ca, {
      method: "POST",
      headers: {
        "Content-Type":
          body instanceof URLSearchParams
            ? "application/x-www-form-urlencoded"
            : "application/json",
        ...(bearer && { Authorization: `Bearer ${bearer}` }),
      },
      body: body instanceof URLSearchParams ? body.toString() : JSON.stringify(body),
    });
    expect(response.status, response.status >= 400 ? response.body : undefined).toBeLessThan(300);
    return JSON.parse(response.body);
  }
  const token = (params: Record<string, string>) =>
    post(`${idp}/oauth2/token`, new URLSearchParams(params));
  const session = await token({
    grant_type: "password",
    client_id: "01a22309-c40d-7a69-be00-aafa0eda997c",
    username,
    password,
    scope: "openid profile email",
  });
  const exchange = async (resource: string) =>
    (
      await token({
        grant_type: "urn:ietf:params:oauth:grant-type:token-exchange",
        subject_token_type: "urn:ietf:params:oauth:token-type:access_token",
        subject_token: session.access_token,
        resource,
      })
    ).access_token as string;
  const registration = await post(
    `${idp}/oauth2/register`,
    {
      application: { uri: application, name: "Join fixture" },
      client_name: "Join fixture",
      profile: "web_application",
      token_endpoint_auth_method: "none",
      client_type: "public",
      redirect_uris: [`${app}/setup/join`],
      response_types: ["code"],
      allowed_scopes: ["openid", "profile", "email"],
      allowed_grant_types: [
        "authorization_code",
        "refresh_token",
        "urn:ietf:params:oauth:grant-type:token-exchange",
      ],
    },
    await exchange(idp)
  );
  const deviceToken = await exchange(device);
  const key = generateKeyPairSync("ed25519").publicKey.export({
    format: "jwk",
  });
  const publicKey = Buffer.from(key.x ?? "", "base64url").toString("hex");
  await post(
    `${device}/devices/enrollments`,
    { name: "Accepting Device", publicKey, address: "127.0.0.1:23456" },
    deviceToken
  );
  const devices = async () => {
    const response = await api(`${device}/devices`, ca, {
      headers: { Authorization: `Bearer ${deviceToken}` },
    });
    expect(response.status).toBe(200);
    return JSON.parse(response.body) as {
      id: string;
      name: string;
      publicKey: string;
      state: string;
    }[];
  };
  return {
    idp,
    device,
    storage,
    application,
    client: registration.client_id as string,
    publicKey,
    username,
    password,
    devices,
  };
}

nodeTest("Join refuses Storage outside the selected Installation", async ({ node }) => {
  const { app, base, browser, ca } = node;
  const remote = await remoteInstallation(node);
  const page = await browser.newPage();
  const nodeCode = await choose(page, node, "join");
  const endpoint = `${base}/setup/join`;
  const post = (body: object) =>
    api(endpoint, ca, {
      method: "POST",
      headers: {
        Origin: app,
        "Content-Type": "application/json",
        Authorization: `Setup ${nodeCode}`,
      },
      body: JSON.stringify(body),
    });
  const before = await remote.devices();
  expect(
    (
      await post({
        action: "prepare",
        intent: {
          issuer: remote.idp,
          device: remote.device,
          storage: `${base}/storage`,
          clientId: remote.client,
          application: remote.application,
          acceptingPublicKey: remote.publicKey,
          name: "Wrong Installation",
          address: "127.0.0.1:23457",
        },
      })
    ).status
  ).toBe(200);
  const refused = await post({
    action: "request",
    accessToken: "must-not-be-forwarded",
  });
  expect(refused.status).toBe(409);
  expect(await descriptor(page, base)).toEqual({ state: "joining" });
  expect(await remote.devices()).toEqual(before);
});

nodeTest(
  "default Join resumes pending Device approval and retains it without a local authority",
  async ({ node }) => {
    const { app, base, browser, ca, data, pm } = node;
    const remote = await remoteInstallation(node);
    const page = await browser.newPage();
    const pmPage = await browser.newPage();
    await passwordManagerWhileWaiting(pmPage, pm, base, app);
    const nodeCode = await choose(page, node, "join");
    await expect(page.getByLabel("Local join helper")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Prepare join" })).toBeVisible();
    const nodeCodeField = page.getByLabel("Node setup code", { exact: true });
    await expect(nodeCodeField).toHaveCount(0);
    expect(await descriptor(page, base)).toEqual({ state: "joining" });
    const endpoint = `${base}/setup/join`;
    const unauthorized = await api(endpoint, ca, {
      method: "POST",
      headers: { Origin: app, "Content-Type": "application/json" },
      body: '{"action":"resume"}',
    });
    expect(unauthorized.status).toBe(401);

    const name = "Joined through unified";
    for (const [label, value] of [
      ["Installation issuer", remote.idp],
      ["Device API", remote.device],
      ["Storage API", remote.storage],
      ["Join OAuth client ID", remote.client],
      ["Join Application URI", remote.application],
      ["Accepting Device public key", remote.publicKey],
      ["Joining Device name", name],
      ["Joining Device address", "127.0.0.1:23457"],
    ] as const)
      await page.getByLabel(label, { exact: true }).fill(value);
    await page.getByRole("button", { name: "Prepare join" }).click();
    await page.getByRole("button", { name: "Sign in to Installation" }).click();
    await page.getByLabel("Username", { exact: true }).fill(remote.username);
    await page.getByLabel("Password", { exact: true }).fill(remote.password);
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    await page.getByRole("button", { name: "Allow", exact: true }).click();
    await expect(page.getByText("Signed in to the Installation.")).toBeVisible();
    expect((await remote.devices()).some((device) => device.name === name)).toBe(false);
    await expect(nodeCodeField).toHaveValue("");
    await nodeCodeField.fill(nodeCode);
    await page.getByRole("button", { name: "Request pairing" }).click();
    await expect(page.getByText("Pairing is pending.")).toBeVisible();
    const pending = (await remote.devices()).find((device) => device.name === name);
    expect(pending?.state).toBe("pending");
    if (!pending) throw new Error("Missing pending Device");
    expect(await descriptor(page, base)).toEqual({ state: "joining" });
    await node.restart();
    await page.goto(app);
    await expect(page).toHaveURL(`${app}/setup/join`);
    await expect(nodeCodeField).toHaveValue("");
    await nodeCodeField.fill(nodeCode);
    await page.getByRole("button", { name: "Resume join" }).click();
    await expect(page.getByText("Pairing is pending.")).toBeVisible();
    await page.getByRole("button", { name: "Approve this Device" }).click();
    await expect(page.getByText("This Node joined as a Device.")).toBeVisible();
    await node.restart();
    const fresh = await browser.newPage();
    await fresh.goto(app);
    await expect(fresh).toHaveURL(`${app}/setup/join`);
    await expect(fresh.getByText("This Node joined as a Device.")).toBeVisible();
    await expect(fresh.getByText(pending.id, { exact: true })).toBeVisible();
    await expect(fresh.getByText(pending.publicKey, { exact: true })).toBeVisible();
    expect(await descriptor(fresh, base)).toEqual({
      state: "ready",
      idp: remote.idp,
      storage: remote.storage,
    });
    expect((await readdir(data)).sort()).toEqual(["unified.redb"]);
    const approved = (await remote.devices()).filter((device) => device.name === name);
    expect(approved).toHaveLength(1);
    expect(approved[0]).toMatchObject({
      id: pending.id,
      publicKey: pending.publicKey,
      state: "approved",
    });
    expect(await status(`${base}/idp/.well-known/openid-configuration`, ca)).toBe(404);
    for (const owner of owners) {
      await expect(stat(resolve(data, owner))).rejects.toMatchObject({
        code: "ENOENT",
      });
      await expect(stat(resolve(data, `${owner}.setup-host`))).rejects.toMatchObject({
        code: "ENOENT",
      });
    }
    const pmSession = await passwordManagerSignin(
      pmPage,
      {
        origin: pm,
        idp: remote.idp,
        storage: remote.storage,
        username: remote.username,
        password: remote.password,
      },
      true
    );
    await pmPage.getByRole("button", { name: "Lock vault" }).click();
    const owner = installationOwner(new URL(remote.storage).origin, node.ca);
    const write = await owner.exchange(pmSession, "storage:databases", "write");
    const unrelated = await owner.json<{ id: string }>(
      `${remote.storage}/databases`,
      write,
      "POST",
      {
        name: "Unrelated database",
      }
    );
    const read = await owner.exchange(pmSession, "storage:databases", "read");
    const catalog = () => owner.json<{ id: string }[]>(`${remote.storage}/databases`, read);
    const keylessOnly = await catalog();
    await pmPage.getByRole("button", { name: "Connect local database" }).click();
    await pmPage.getByRole("button", { name: "Confirm and upload" }).click();
    await expect(pmPage.getByRole("alert")).toContainText("First upload was not started");
    expect(await catalog()).toEqual(keylessOnly);
    const decoy = await owner.json<{ id: string }>(
      `${remote.storage}/databases/ensure`,
      write,
      "POST",
      {
        creationKey: "unrelated-key",
        name: "Password Manager local database",
      }
    );
    expect(decoy.id).not.toBe(unrelated.id);
    const before = await catalog();
    await pmPage.getByRole("button", { name: "Find remote database" }).click();
    await expect(
      pmPage.getByText("No Password Manager database is available to restore.")
    ).toBeVisible();
    await expect(pmPage.getByRole("button", { name: "Approve and merge" })).toHaveCount(0);
    expect(await catalog()).toEqual(before);
  }
);
