import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { generateKeyPairSync } from "node:crypto";
import { once } from "node:events";
import {
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rm,
  stat,
  writeFile,
} from "node:fs/promises";
import { request } from "node:https";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { chromium, expect, type Page, test } from "@playwright/test";
import {
  localRecord,
  localSecret,
  localVault,
  masterPassword,
  passwordManagerSignin,
  passwordManagerWhileWaiting,
} from "./password-manager-setup";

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
  if (!address || typeof address === "string")
    throw new Error("No loopback port");
  return address.port;
}

function run(
  command: string,
  args: string[],
  env: NodeJS.ProcessEnv = process.env,
) {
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
    "basicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:of.localhost,DNS:unified.localhost,DNS:password-manager.localhost,DNS:*.of.localhost,DNS:*.unified.localhost,DNS:*.password-manager.localhost,DNS:remote.localhost,DNS:*.remote.localhost,DNS:remote-ui.localhost,DNS:*.remote-ui.localhost\n",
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
  if (!child?.pid || child.exitCode !== null || child.signalCode !== null)
    return;
  const exited = once(child, "exit");
  process.kill(-child.pid, "SIGTERM");
  if (
    await Promise.race([
      exited.then(() => false),
      delay(10_000, true, { ref: false }),
    ])
  ) {
    process.kill(-child.pid, "SIGKILL");
    await exited;
  }
}

async function code(path: string, raw = false) {
  const text = await readFile(path, "utf8");
  const value = raw ? text : text.split("\n")[1];
  if (
    !value ||
    !/^[a-f0-9]{64}$/.test(value) ||
    (await stat(path)).mode & 0o077
  ) {
    throw new Error(
      "Setup code not available through protected local management",
    );
  }
  return value;
}

async function launchNode(root: string) {
  const tls = await tlsFixture(root);
  const ca = await readFile(tls.ca);
  const port = await freePort();
  const data = resolve(root, "node");
  const replicas = resolve(root, "replicas");
  await mkdir(replicas, { mode: 0o700 });
  await mkdir(data, { recursive: true, mode: 0o700 });
  await writeFile(
    resolve(data, "device.yaml"),
    `replica_root: ${JSON.stringify(replicas)}\n`,
    {
      mode: 0o600,
    },
  );
  // Keep all fixture frontends from loading developer .env files.
  const envDir = resolve(root, "frontend-env");
  await mkdir(envDir);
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
    OF_APP_ENV_DIR: envDir,
    PORTLESS_STATE_DIR: resolve(root, "proxy"),
    PORTLESS_PORT: String(port),
    PORTLESS_SYNC_HOSTS: "0",
    SSL_CERT_FILE: tls.ca,
    NODE_EXTRA_CA_CERTS: tls.ca,
  });
  let backend: ChildProcess | undefined;
  const children: ChildProcess[] = [];
  const launch = (
    command: string,
    args: string[],
    extraEnv?: NodeJS.ProcessEnv,
  ) => {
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
    await expect
      .poll(() => status(`https://unified.localhost:${port}`, ca))
      .not.toBe(0);
    const url = (name: string) =>
      run("pnpm", ["exec", "portless", "get", name], env);
    const base = url("unified");
    const app = url("of");
    const pm = url("password-manager");
    const ready = (url: string) =>
      expect.poll(() => status(url, ca), { timeout: 60_000 }).toBe(200);
    const startBackend = async () => {
      // Match the seeded runner's stack allowance for backend SQL workloads.
      const backendEnv = { RUST_MIN_STACK: "67108864" };
      const { E2E_BACKEND_BIN: binary } = process.env;
      backend = binary
        ? launch(
            "pnpm",
            [
              "exec",
              "portless",
              "run",
              "--name",
              "unified",
              binary,
              "setup",
              "--data-dir",
              data,
            ],
            backendEnv,
          )
        : launch("just", ["unified", "--data-dir", data], backendEnv);
      await ready(`${base}/setup/node`);
    };
    await startBackend();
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
      PUBLIC_UNIFIED_ORIGIN: base,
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
      replicas,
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
    async (base) =>
      (await fetch(`${base}/setup/node`, { cache: "no-store" })).json(),
    base,
  );
}

async function select(
  page: Page,
  base: string,
  choice: "create" | "join",
  code?: string,
) {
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
    { base, choice, code },
  );
}

async function choose(
  page: Page,
  node: { app: string; base: string; data: string },
  choice: "create" | "join",
) {
  await page.goto(node.app);
  await expect(
    page.getByRole("heading", { name: "Set up this Node" }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Start a new Installation" }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Join an existing Installation" }),
  ).toBeVisible();
  expect(await descriptor(page, node.base)).toEqual({
    state: "awaiting_choice",
  });
  expect(await select(page, node.base, choice)).toBe(401);
  for (const owner of owners) {
    await expect(
      stat(resolve(node.data, `${owner}.setup-host`)),
    ).rejects.toMatchObject({
      code: "ENOENT",
    });
  }
  const nodeCode = await code(resolve(node.data, "node-admission/state"), true);
  await page.getByLabel("Node setup code", { exact: true }).fill(nodeCode);
  await page
    .getByRole("button", {
      name:
        choice === "create"
          ? "Start a new Installation"
          : "Join an existing Installation",
    })
    .click();
  await expect(page).toHaveURL(
    `${node.app}/setup/${choice === "create" ? "installation" : "join"}`,
  );
  expect(
    await select(
      page,
      node.base,
      choice === "create" ? "join" : "create",
      nodeCode,
    ),
  ).toBe(409);
  return nodeCode;
}

async function disableWebLocks(page: Page) {
  await page.addInitScript(() => {
    Object.defineProperty(Navigator.prototype, "locks", { value: undefined });
  });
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
    await disableWebLocks(pmPage);
    const vaultId = await passwordManagerWhileWaiting(pmPage, pm, base, app);
    if (!vaultId)
      throw new Error("Password Manager did not expose the new vault ID");
    const nodeCode = await choose(page, node, "create");
    await expect(
      page.getByLabel("Administrator username", { exact: true }),
    ).toBeVisible();
    await expect(page.getByLabel(/setup code/i)).toHaveCount(0);
    await expect
      .poll(() => descriptor(page, base))
      .toEqual({ state: "creating" });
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
          [
            "POST",
            [
              "admission",
              "create",
              "intent",
              "cancel",
              "challenge",
              "register",
            ],
          ],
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
    await page
      .getByLabel("Administrator username", { exact: true })
      .fill(username);
    await page
      .getByLabel("Administrator password", { exact: true })
      .fill(password);
    const [accepted] = await Promise.all([
      page.waitForResponse(
        (res) => res.url() === endpoint && res.request().method() === "POST",
      ),
      page.getByRole("button", { name: "Create", exact: true }).click(),
    ]);
    expect(accepted.status()).toBe(202);
    await expect(page).toHaveURL(`${app}/signin`, { timeout: 60_000 });
    expect(streams).toBe(1);
    expect(snapshots).toBeLessThanOrEqual(2);
    expect((await readdir(data)).sort()).toEqual([
      "device.yaml",
      "unified.redb",
    ]);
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
          new URL(res.url()).pathname === "/idp/oauth2/token" &&
          res.request().method() === "POST",
      );
      await page.getByRole("button", { name: "Sign in", exact: true }).click();
      const token = await response;
      expect(
        new URLSearchParams(token.request().postData() ?? "").get("client_id"),
      ).toBe(ready.login_client.client_id);
      return token.ok() ? ((await token.json()).access_token as string) : null;
    };
    expect(await signIn("admin@local.test", "password")).toBeNull();
    expect(await signIn(username, password)).toEqual(expect.any(String));
    await expect(page).not.toHaveURL(`${app}/signin`);
    await page.goto(`${app}/applications`);
    const applicationRows = page.locator("tbody tr");
    await expect(applicationRows).toHaveCount(4);
    const applicationList = page.locator("tbody");
    for (const name of ["idp", "device", "storage", "Management"])
      await expect(
        applicationList.getByRole("link", { name, exact: true }),
      ).toBeVisible();
    for (const uri of [idp, `${base}/device`, storage, "of:management"])
      await expect(
        applicationList.getByRole("cell", { name: uri, exact: true }),
      ).toBeVisible();
    await expect(applicationList).not.toContainText("Independent");
    await expect(applicationList).not.toContainText("/infrastructure");
    await applicationList
      .getByRole("link", { name: "idp", exact: true })
      .click();
    await expect(page.getByText("No roles found.")).toBeVisible();
    await expect(page.getByText("No permissions found.")).toBeVisible();
    await page.goto(`${app}/applications`);
    await applicationList
      .getByRole("link", { name: "Management", exact: true })
      .click();
    await expect(
      page.getByRole("cell", { name: "admin", exact: true }),
    ).toBeVisible();
    for (const permission of [
      "idp.clients.read",
      "idp.clients.create",
      "idp.clients.update",
      "idp.clients.delete",
      "idp.users.read",
      "idp.applications.read",
      "management.devices.read",
    ])
      await expect(
        page.getByRole("cell", { name: permission, exact: true }),
      ).toHaveCount(1);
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
      "idp.users.read",
      "idp.applications.read",
      "management.devices.read",
    ])
      await expect(
        editRole.getByRole("checkbox", { name: permission, exact: true }),
      ).toBeChecked();
    await editRole.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect(
      page.getByRole("link", {
        name: ready.login_client.client_id,
        exact: true,
      }),
    ).toBeVisible();
    await page.goto(`${app}/users`);
    await page
      .getByRole("row")
      .filter({ hasText: username })
      .getByRole("link")
      .first()
      .click();
    const assignedRoles = page.getByRole("table");
    await expect(
      assignedRoles.getByRole("cell", { name: "Management", exact: true }),
    ).toBeVisible();
    await expect(
      assignedRoles.getByRole("cell", { name: "admin", exact: true }),
    ).toHaveCount(1);
    await expect(assignedRoles).not.toContainText("local-client-reader");
    await page.goto(`${app}/clients/${ready.login_client.client_id}`);
    await expect(
      page.getByRole("region", { name: "Client", exact: true }),
    ).toContainText("Management UI - Operator login");
    await node.restart();
    await expect
      .poll(() => descriptor(page, base).catch(() => undefined), {
        timeout: 60_000,
      })
      .toEqual(ready);
    await expectNoOwnerSetupRoutes();
    await page.goto(app);
    await expect(
      page.getByRole("heading", { name: "Dashboard", exact: true }),
    ).toBeVisible();
    await page.goto(`${app}/signin`);
    const operatorToken = await signIn(username, password);
    expect(operatorToken).toEqual(expect.any(String));
    if (!operatorToken) throw new Error("Missing operator token");
    expect(await status(`${idp}/.well-known/openid-configuration`, ca)).toBe(
      200,
    );
    for (const endpoint of [
      `${base}/setup/node`,
      `${idp}/.well-known/openid-configuration`,
      `${storage}/health`,
    ]) {
      expect(
        (await api(endpoint, ca, { headers: { Origin: pm } })).origin,
      ).toBe(pm);
      expect(
        (
          await api(endpoint, ca, {
            headers: { Origin: "https://other.localhost" },
          })
        ).origin,
      ).toBeUndefined();
    }
    expect(await descriptor(pmPage, base)).toEqual(ready);
    const auth = { origin: pm, idp, username, password };
    const pmSession = await passwordManagerSignin(pmPage, auth);
    const owner = installationOwner(base, ca);
    const read = await owner.exchange(pmSession, "storage:databases", "read");
    const lookup = `${storage}/databases/by-creation-key?creation_key=password-manager-v2`;
    let resourceId = "";
    await expect
      .poll(async () => {
        const response = await owner.call(lookup, read);
        if (response.status === 200) resourceId = JSON.parse(response.body).id;
        return resourceId;
      })
      .not.toBe("");
    const query = (...sql: string[]) =>
      owner.call(`${storage}/databases/${resourceId}/sql`, read, "POST", {
        statements: sql.map((statement) => ({ sql: statement, params: [] })),
      });
    const remote = () =>
      query("SELECT vault_id, ciphertext, nonce FROM secrets ORDER BY id");
    const remoteVaults = () => query("SELECT * FROM vaults ORDER BY id");
    const readVaultIds = async () => {
      const response = await query("SELECT id FROM vaults ORDER BY id");
      const results = (
        JSON.parse(response.body) as {
          results: { rows: { value: string }[][] }[];
        }
      ).results;
      return results
        .flatMap(({ rows }) => rows)
        .flatMap((row) => (row[0] ? [row[0].value] : []));
    };
    await expect.poll(async () => (await remote()).status).toBe(200);
    const saved = await remote();
    const catalog = await owner.call(lookup, read);
    expect(catalog.status, catalog.body).toBe(200);
    const savedVaults = await remoteVaults();
    expect(savedVaults.status, savedVaults.body).toBe(200);
    const vaultRows = (
      JSON.parse(savedVaults.body) as { results: { rows: unknown[][] }[] }
    ).results.flatMap(({ rows }) => rows);
    expect(vaultRows).toHaveLength(1);
    expect(vaultRows[0]).toHaveLength(6);
    for (const plaintext of [
      localVault,
      localRecord,
      localSecret,
      masterPassword,
    ]) {
      expect(catalog.body).not.toContain(plaintext);
      expect(saved.body).not.toContain(plaintext);
      expect(savedVaults.body).not.toContain(plaintext);
    }
    expect(await readdir(data)).not.toContain("sync-staging");
    const replicaEntries = await readdir(resolve(node.replicas, "databases"), {
      recursive: true,
    });
    expect(replicaEntries).toContainEqual(
      expect.stringMatching(new RegExp(`^[^/]+/[^/]+/${resourceId}\\.redb$`)),
    );
    expect(JSON.parse(saved.body).results[0].rows).toEqual([
      [
        { type: "text", value: vaultId },
        { type: "text", value: expect.stringMatching(/^[A-Za-z0-9+/]+=*$/) },
        { type: "text", value: expect.stringMatching(/^[A-Za-z0-9+/]{16}$/) },
      ],
    ]);

    const complete = (page: Page) =>
      page.getByText("Sync status: Synced", { exact: true });
    const unlock = async (page: Page, id = vaultId) => {
      await page.getByRole("button", { name: new RegExp(id) }).click();
      await page
        .getByLabel("Master password", { exact: true })
        .fill(masterPassword);
      await page.getByRole("button", { name: "Unlock", exact: true }).click();
      await expect(page).toHaveURL(`${pm}/vault`);
    };
    await pmPage.reload();
    await expect(complete(pmPage)).toBeVisible();
    await expect(
      pmPage.getByRole("button", {
        name: /Connect local database|Find remote database|Sync now/,
      }),
    ).toHaveCount(0);
    expect((await remote()).body).toBe(saved.body);
    const vault = pmPage.getByRole("button", { name: new RegExp(vaultId) });
    await expect(vault).toContainText("Encrypted vault");
    await expect(vault).not.toContainText(localVault);
    await expect(pmPage.getByText(localVault, { exact: true })).toHaveCount(0);
    await unlock(pmPage);
    await expect(
      pmPage
        .getByRole("navigation", { name: "Main navigation" })
        .getByRole("heading", {
          name: localVault,
          exact: true,
        }),
    ).toBeVisible();
    await expect(
      pmPage
        .getByRole("navigation", { name: "Main navigation" })
        .getByText("Sync status: Synced"),
    ).toBeVisible();

    await pmPage
      .getByRole("button", { name: localRecord, exact: true })
      .click();
    await pmPage
      .getByRole("region", { name: "Item details" })
      .getByRole("button", { name: "Edit", exact: true })
      .click();
    await expect(pmPage.getByLabel("Notes", { exact: true })).toBeVisible();
    await pmPage.context().setOffline(true);
    const changed = "Edited offline before reconnect";
    await pmPage.getByLabel("Notes", { exact: true }).fill(changed);
    await pmPage.getByRole("button", { name: "Save changes" }).click();
    await expect(
      pmPage.getByRole("button", { name: "Save changes" }),
    ).toHaveCount(0);
    expect((await remote()).body).toBe(saved.body);
    await pmPage.context().setOffline(false);
    await expect.poll(async () => (await remote()).body).not.toBe(saved.body);
    expect((await remote()).body).not.toContain(changed);

    await pmPage.context().setOffline(true);
    await node.restart();
    const restored = await browser.newPage();
    await disableWebLocks(restored);
    await passwordManagerSignin(restored, auth);
    await expect(complete(restored)).toBeVisible();
    await unlock(restored);
    await restored
      .getByRole("button", { name: localRecord, exact: true })
      .click();
    await restored
      .getByRole("region", { name: "Item details" })
      .getByRole("button", { name: "Edit", exact: true })
      .click();
    await expect(restored.getByLabel("Notes", { exact: true })).toHaveValue(
      changed,
    );
    await pmPage.context().setOffline(false);
    const changedAgain = "Updated from the restored browser";
    const prior = (await remote()).body;
    await restored.getByLabel("Notes", { exact: true }).fill(changedAgain);
    await restored.getByRole("button", { name: "Save changes" }).click();
    await expect.poll(async () => (await remote()).body).not.toBe(prior);
    await pmPage.getByRole("button", { name: "Lock vault" }).click();
    await pmPage.reload();
    await expect(complete(pmPage)).toBeVisible();
    await unlock(pmPage);
    await pmPage
      .getByRole("button", { name: localRecord, exact: true })
      .click();
    await pmPage
      .getByRole("region", { name: "Item details" })
      .getByRole("button", { name: "Edit", exact: true })
      .click();
    await expect(pmPage.getByLabel("Notes", { exact: true })).toHaveValue(
      changedAgain,
    );

    const independentContext = await browser.newContext();
    const independent = await independentContext.newPage();
    await disableWebLocks(independent);
    const otherVault = "Independent vault";
    await independent.goto(pm);
    await independent.getByRole("button", { name: "Create new vault" }).click();
    await independent.getByLabel("Vault name").fill(otherVault);
    await independent
      .getByLabel("Master password", { exact: true })
      .fill(masterPassword);
    await independent.getByLabel("Confirm password").fill(masterPassword);
    await independent
      .getByRole("button", { name: "Create vault", exact: true })
      .click();
    const deleted = "Deleted before merge";
    await independent
      .getByRole("button", { name: "New item", exact: true })
      .click();
    await independent
      .getByRole("menuitem", { name: "New secure note" })
      .click();
    await independent
      .getByRole("textbox", { name: "Name", exact: true })
      .fill(deleted);
    await independent
      .getByLabel("Notes", { exact: true })
      .fill("Deletion must stay in history.");
    await independent.getByRole("button", { name: "Create item" }).click();
    const row = independent
      .getByRole("listitem")
      .filter({ has: independent.getByText(deleted, { exact: true }) });
    await row
      .getByRole("button", { name: /^(Delete|Move to Trash)(: .+)?$/ })
      .click();
    await independent
      .getByRole("dialog", { name: "Move to Trash?" })
      .getByRole("button", { name: "Confirm delete" })
      .click();
    const navigation = independent.getByRole("navigation", {
      name: "Main navigation",
    });
    await navigation
      .getByRole("button", { name: "Trash", exact: true })
      .click();
    await row.getByRole("button", { name: /^Delete permanently/ }).click();
    await independent
      .getByRole("dialog", { name: "Delete permanently?" })
      .getByRole("button", { name: "Delete permanently", exact: true })
      .click();
    await expect(
      independent.getByText("Trash is empty.", { exact: true }),
    ).toBeVisible();
    await independent.getByRole("button", { name: "Lock vault" }).click();
    const syncUrl = `${storage.replace(/^https/, "wss")}/sync/ws`;
    let droppedReceipt = false;
    let allowResolution = false;
    let publications = 0;
    let resolved = false;
    await independent.routeWebSocket(syncUrl, (socket) => {
      const server = socket.connectToServer();
      // The Postcard intent starts after the six-byte Storage frame header.
      socket.onMessage((message) => {
        const tag = typeof message === "string" ? undefined : message[6];
        if (tag === 11) publications++;
        if (tag === 15 && !allowResolution) {
          void socket.close();
          return;
        }
        server.send(message);
      });
      server.onMessage((message) => {
        const tag = typeof message === "string" ? undefined : message[6];
        if (tag === 12 && !droppedReceipt) {
          droppedReceipt = true;
          void socket.close();
          return;
        }
        if (tag === 16) resolved = true;
        socket.send(message);
      });
    });
    const independentSession = await passwordManagerSignin(independent, auth);
    await expect.poll(() => droppedReceipt).toBe(true);
    await expect.poll(async () => (await readVaultIds()).length).toBe(2);
    await expect(independent.getByRole("button", { name: new RegExp(vaultId) })).toHaveCount(0);
    allowResolution = true;
    await independent.reload();
    await expect(complete(independent)).toBeVisible();
    expect(resolved).toBe(true);
    expect(publications).toBe(1);
    const otherVaultId = (await readVaultIds()).find((id) => id !== vaultId);
    if (!otherVaultId) throw new Error("Missing independent vault ID");
    for (const id of [otherVaultId, vaultId]) {
      await unlock(independent, id);
      await independent.getByRole("button", { name: "Lock vault" }).click();
    }
    const afterMerge = await remote();
    expect(afterMerge.status, afterMerge.body).toBe(200);
    expect(JSON.parse(afterMerge.body).results[0].rows).toHaveLength(1);
    const merged = await query("SELECT * FROM vaults ORDER BY id");
    expect(merged.status, merged.body).toBe(200);
    const mergedRows = (
      JSON.parse(merged.body) as { results: { rows: unknown[][] }[] }
    ).results.flatMap(({ rows }) => rows);
    expect(mergedRows).toHaveLength(2);
    expect(mergedRows.every((row) => row.length === 6)).toBe(true);
    for (const plaintext of [
      otherVault,
      localVault,
      localRecord,
      localSecret,
      masterPassword,
    ])
      expect(merged.body).not.toContain(plaintext);
    const peerTab = await independentContext.newPage();
    await disableWebLocks(peerTab);
    await peerTab.goto(pm);
    await expect(
      peerTab.getByRole("button", { name: "Sign out", exact: true }),
    ).toBeVisible();
    let started = false;
    let cancelled = false;
    // Stall only the exchange under test; the next User must reach real Storage.
    await independent.routeWebSocket(
      (url) => url.href === syncUrl && !started,
      (socket) => {
        started = true;
        socket.onClose(() => {
          cancelled = true;
        });
      },
    );
    await independent.reload();
    await expect.poll(() => started).toBe(true);
    expect(cancelled).toBe(false);
    await peerTab
      .getByRole("button", { name: "Sign out", exact: true })
      .click();
    await expect(
      independent.getByRole("link", { name: "Sign in to sync" }),
    ).toBeVisible();
    await expect(
      independent.getByRole("button", { name: new RegExp(otherVaultId) }),
    ).toBeVisible();
    await expect.poll(() => cancelled).toBe(true);
    await peerTab.close();
    const secondUser = "second@setup.test";
    const idpAdmin = await owner.exchange(
      { clientId: ready.login_client.client_id, accessToken: operatorToken },
      idp,
    );
    await owner.json(`${idp}/users`, idpAdmin, "POST", {
      name: "Second User",
      email: secondUser,
      password,
    });
    await independent.goto(app);
    await independent
      .getByRole("button", { name: "Sign out", exact: true })
      .click();
    await expect(independent).toHaveURL(`${app}/signin`);
    const second = await passwordManagerSignin(
      independent,
      { ...auth, username: secondUser },
      independentSession.clientId,
    );
    await expect(complete(independent)).toBeVisible();
    await expect(
      independent.getByRole("button", { name: new RegExp(otherVaultId) }),
    ).toBeVisible();
    const secondRead = await owner.exchange(
      second,
      "storage:databases",
      "read",
    );
    const secondResource = await owner.json<{ id: string }>(lookup, secondRead);
    expect(secondResource.id).not.toBe(resourceId);
    expect((await query("SELECT * FROM vaults ORDER BY id")).body).toBe(
      merged.body,
    );
    const secondRows = await owner.json<{ results: { rows: unknown[] }[] }>(
      `${storage}/databases/${secondResource.id}/sql`,
      secondRead,
      "POST",
      {
        statements: [{ sql: "SELECT * FROM vaults ORDER BY id", params: [] }],
      },
    );
    expect(secondRows.results[0]?.rows).toEqual(
      JSON.parse(merged.body).results[0].rows,
    );
  },
);

function api(
  url: string,
  ca: Buffer,
  options: {
    method?: string;
    headers?: Record<string, string>;
    body?: string;
  } = {},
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
          }),
        );
        res.on("error", reject);
      },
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
  async function json<T>(
    url: string,
    token: string,
    method?: string,
    body?: object,
  ): Promise<T> {
    const response = await call(url, token, method, body);
    expect(response.status, response.body).toBeLessThan(300);
    return JSON.parse(response.body);
  }
  async function exchange(
    session: { clientId: string; accessToken: string },
    resource: string,
    action?: "read" | "write" | ("read" | "write")[],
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

async function remoteInstallation(
  node: Awaited<ReturnType<typeof launchNode>>,
) {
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
      ...(binary
        ? [binary]
        : [
            "cargo",
            "run",
            "--locked",
            "-p",
            "unified-server",
            "--features",
            "test-fixtures",
            "--",
          ]),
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
    { RUST_MIN_STACK: "67108864" },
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
      PUBLIC_OIDC_APPLICATION_URI: "of:management",
    },
  );
  await node.ready(`${idp}/health`);
  await node.ready(ui);
  async function post(
    path: string,
    body: object | URLSearchParams,
    bearer?: string,
  ) {
    const response = await api(path, ca, {
      method: "POST",
      headers: {
        "Content-Type":
          body instanceof URLSearchParams
            ? "application/x-www-form-urlencoded"
            : "application/json",
        ...(bearer && { Authorization: `Bearer ${bearer}` }),
      },
      body:
        body instanceof URLSearchParams
          ? body.toString()
          : JSON.stringify(body),
    });
    expect(
      response.status,
      response.status >= 400 ? response.body : undefined,
    ).toBeLessThan(300);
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
    await exchange(idp),
  );
  const deviceToken = await exchange(device);
  const key = generateKeyPairSync("ed25519").publicKey.export({
    format: "jwk",
  });
  const publicKey = Buffer.from(key.x ?? "", "base64url").toString("hex");
  await post(
    `${device}/devices/enrollments`,
    { name: "Accepting Device", publicKey, address: "127.0.0.1:23456" },
    deviceToken,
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

nodeTest(
  "Join refuses Storage outside the selected Installation",
  async ({ node }) => {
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
      ).status,
    ).toBe(200);
    const refused = await post({
      action: "request",
      accessToken: "must-not-be-forwarded",
    });
    expect(refused.status).toBe(409);
    expect(await descriptor(page, base)).toEqual({ state: "joining" });
    expect(await remote.devices()).toEqual(before);
  },
);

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
    await expect(
      page.getByRole("button", { name: "Prepare join" }),
    ).toBeVisible();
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
    await expect(
      page.getByText("Signed in to the Installation."),
    ).toBeVisible();
    expect(
      (await remote.devices()).some((device) => device.name === name),
    ).toBe(false);
    await expect(nodeCodeField).toHaveValue("");
    await nodeCodeField.fill(nodeCode);
    await page.getByRole("button", { name: "Request pairing" }).click();
    await expect(page.getByText("Pairing is pending.")).toBeVisible();
    const pending = (await remote.devices()).find(
      (device) => device.name === name,
    );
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
    await expect(
      fresh.getByText("This Node joined as a Device."),
    ).toBeVisible();
    await expect(fresh.getByText(pending.id, { exact: true })).toBeVisible();
    await expect(
      fresh.getByText(pending.publicKey, { exact: true }),
    ).toBeVisible();
    expect(await descriptor(fresh, base)).toEqual({
      state: "ready",
      idp: remote.idp,
      storage: remote.storage,
    });
    expect((await readdir(data)).sort()).toEqual([
      "device.yaml",
      "unified.redb",
    ]);
    const approved = (await remote.devices()).filter(
      (device) => device.name === name,
    );
    expect(approved).toHaveLength(1);
    expect(approved[0]).toMatchObject({
      id: pending.id,
      publicKey: pending.publicKey,
      state: "approved",
    });
    expect(
      await status(`${base}/idp/.well-known/openid-configuration`, ca),
    ).toBe(404);
    for (const owner of owners) {
      await expect(stat(resolve(data, owner))).rejects.toMatchObject({
        code: "ENOENT",
      });
      await expect(
        stat(resolve(data, `${owner}.setup-host`)),
      ).rejects.toMatchObject({
        code: "ENOENT",
      });
    }
    await passwordManagerSignin(pmPage, {
      origin: pm,
      idp: remote.idp,
      username: remote.username,
      password: remote.password,
    });
    await expect(
      pmPage.getByText("Sync status: Synced", { exact: true }),
    ).toBeVisible();
    await expect(
      pmPage.getByRole("button", { name: /Encrypted vault/ }),
    ).toBeVisible();
  },
);
