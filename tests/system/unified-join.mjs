import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { request } from "node:http";
import { createServer } from "node:https";
import { createServer as tcpServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { setTimeout } from "node:timers/promises";
import { setDefaultCACertificates } from "node:tls";

const binary = resolve(process.argv[2] ?? "target/debug/unified-server");
const transfer = process.argv.includes("--transfer");
const root = await mkdtemp(join(tmpdir(), "of-unified-join-"));
const cleanup = [];
const host = "127.0.0.1";
const password = "system-test-initial-password";
const administrator = "join-admin@local.test";

async function listen(server) {
  server.listen(0, host);
  await once(server, "listening");
  return server.address().port;
}

async function node(name, tls, cert) {
  const origin = `https://management-${name}.localhost`;
  const reservation = tcpServer();
  const port = await listen(reservation);
  await new Promise((done) => reservation.close(done));
  let addressFailures = 0;
  let failAddressDiscovery = false;
  const proxy = createServer(tls, (incoming, outgoing) => {
    if (failAddressDiscovery && incoming.url === "/device/device") {
      addressFailures++;
      outgoing.writeHead(502).end();
      return;
    }
    const upstream = request(
      {
        hostname: host,
        port,
        method: incoming.method,
        path: incoming.url,
        headers: incoming.headers,
      },
      (response) => {
        outgoing.writeHead(response.statusCode, response.headers);
        response.pipe(outgoing);
      }
    );
    upstream.on("error", () => outgoing.writeHead(502).end());
    incoming.pipe(upstream);
  });
  const base = `https://${host}:${await listen(proxy)}`;
  cleanup.push(() => new Promise((done) => proxy.close(done)));
  const data = join(root, name);
  let child;
  const stop = async () => {
    if (child?.exitCode === null && child.signalCode === null) {
      const exited = once(child, "exit");
      child.kill("SIGKILL");
      await exited;
    }
  };
  cleanup.push(stop);
  const start = () => {
    child = spawn(binary, ["serve", "--data-dir", data, "--origin", origin], {
      env: {
        ...process.env,
        PORTLESS_URL: base,
        PUBLIC_BASE_URL: base,
        PORT: String(port),
        SSL_CERT_FILE: cert,
      },
      stdio: "inherit",
    });
  };
  start();
  return {
    base,
    data,
    origin,
    start,
    stop,
    failAddressDiscovery: () => {
      failAddressDiscovery = true;
    },
    addressFailures: () => addressFailures,
    code: async () => (await readFile(join(data, "node-admission/state"), "utf8")).trim(),
  };
}

async function call(node, path, body, code, expected = 200) {
  const response = await fetch(`${node.base}${path}`, {
    headers: {
      Origin: node.origin,
      ...(code ? { Authorization: `Setup ${code}` } : {}),
      ...(body === undefined ? {} : { "Content-Type": "application/json" }),
    },
    ...(body === undefined ? {} : { method: "POST", body: JSON.stringify(body) }),
    signal: AbortSignal.timeout(15_000),
    redirect: "error",
  });
  const text = await response.text();
  assert.equal(response.status, expected, `${path}: ${response.status === expected ? "" : text}`);
  return expected === 200 ? JSON.parse(text) : undefined;
}

async function status(node, state) {
  const deadline = Date.now() + 90_000;
  while (Date.now() < deadline) {
    const current = await call(node, "/setup/node").catch(() => undefined);
    if (current?.state === state) return current;
    assert.notEqual(current?.state, "blocked");
    await setTimeout(50);
  }
  assert.fail(`Node did not reach ${state}`);
}

async function checkNativeTransfer(a, b, ready, accessToken, userId, aId, bId) {
  async function exchange(resource, actions) {
    const form = new URLSearchParams({
      grant_type: "urn:ietf:params:oauth:grant-type:token-exchange",
      client_id: ready.login_client.client_id,
      resource,
      subject_token: accessToken,
      subject_token_type: "urn:ietf:params:oauth:token-type:access_token",
    });
    if (actions) form.set("authorization_details", JSON.stringify([{ type: "storage", actions }]));
    const response = await fetch(`${ready.idp}/oauth2/token`, {
      method: "POST",
      body: form,
      signal: AbortSignal.timeout(15_000),
      redirect: "error",
    });
    assert.equal(response.status, 200);
    return (await response.json()).access_token;
  }
  const owner = await exchange("storage:databases", ["read", "write"]);
  const management = await exchange("idp-management");
  const kvOwner = await exchange("storage:kv", ["read", "write"]);
  async function storage(path, token, method, body, expected = 200) {
    const response = await fetch(`${ready.storage}${path}`, {
      method,
      headers: {
        Authorization: `Bearer ${token}`,
        "Content-Type": "application/json",
      },
      ...(body === undefined ? {} : { body: JSON.stringify(body) }),
      signal: AbortSignal.timeout(15_000),
      redirect: "error",
    });
    const text = await response.text();
    assert.equal(response.status, expected, `${method} ${path}: ${text}`);
    return text ? JSON.parse(text) : undefined;
  }
  const creationKey = `selected-${randomUUID()}`;
  const selected = await storage("/databases/ensure", owner, "PUT", {
    name: "Selected native SQL",
    creationKey,
  });
  const control = await storage("/databases", owner, "POST", { name: "A-only native SQL" }, 201);
  const overSql = await storage(
    "/databases",
    owner,
    "POST",
    { name: "Over-bound native SQL" },
    201
  );
  const { applicationId } = await storage(`/databases/${selected.id}`, owner, "GET");
  const kv = await storage("/kv", kvOwner, "POST", { name: "Selected native KV" }, 201);
  const overKv = await storage("/kv", kvOwner, "POST", { name: "Over-bound native KV" }, 201);
  const marker = `native-transfer-${randomUUID()}`;
  for (const { id } of [selected, control]) {
    await storage(`/databases/${id}/sql`, owner, "POST", {
      statements: [
        { sql: "CREATE TABLE acceptance (value TEXT PRIMARY KEY)" },
        { sql: `INSERT INTO acceptance VALUES ('${marker}')` },
      ],
    });
  }
  for (const [deviceId, resourceId, resourceKind] of [
    [aId, control.id, "sql"],
    [aId, selected.id, "sql"],
    [bId, selected.id, "sql"],
    [aId, overSql.id, "sql"],
    [bId, overSql.id, "sql"],
    [aId, kv.id, "kv"],
    [bId, kv.id, "kv"],
    [aId, overKv.id, "kv"],
    [bId, overKv.id, "kv"],
  ]) {
    await storage(
      "/selections",
      management,
      "PUT",
      {
        deviceId,
        userId,
        applicationId,
        resourceKind,
        resourceId,
      },
      204
    );
  }
  const remote = await storage(
    `/selections?${new URLSearchParams({ deviceId: bId, userId, applicationId })}`,
    management,
    "GET"
  );
  assert.ok(remote.items.some((item) => item.resourceId === selected.id));
  assert.equal(
    remote.readiness.find((entry) => entry.resourceId === selected.id)?.readiness,
    "unknown",
    "saving a remote Selection does not verify its Replica"
  );
  const replica = (node, id, extension = "redb") =>
    join(node.data, "replicas", "databases", userId, applicationId, `${id}.${extension}`);
  function transferCommand(command, path, ...values) {
    execFileSync(
      join(dirname(binary), "examples/check-native-transfer"),
      [command, path, ...values],
      { stdio: "inherit", timeout: 15_000 }
    );
  }
  async function hasMarkers(path, ...markers) {
    const bytes = await readFile(path).catch((error) => {
      if (error.code !== "ENOENT") throw error;
    });
    return bytes && markers.every((value) => bytes.includes(Buffer.from(value)));
  }
  async function restart() {
    a.start();
    b.start();
    await status(a, "ready");
    await status(b, "ready");
  }
  const deadline = Date.now() + 65_000;
  while (Date.now() < deadline) {
    if (await hasMarkers(replica(b, selected.id), marker)) {
      await a.stop();
      await b.stop();
      await assert.rejects(readFile(replica(b, control.id)), { code: "ENOENT" });
      transferCommand("sql-check", replica(b, selected.id), marker);
      const left = `offline-a-${randomUUID()}`;
      const right = `offline-b-${randomUUID()}`;
      transferCommand("sql-write", replica(a, selected.id), left);
      transferCommand("sql-write", replica(b, selected.id), right);
      transferCommand("sql-write-sized", replica(a, overSql.id), "over-sql", "1638400");
      transferCommand("kv-write", replica(a, kv.id, "kv.redb"), "left", left);
      transferCommand("kv-write-sized", replica(a, overKv.id, "kv.redb"), "oversized", "1638400");
      await restart();
      const kvDeadline = Date.now() + 65_000;
      while (!(await hasMarkers(replica(b, kv.id, "kv.redb"), left))) {
        assert.ok(Date.now() < kvDeadline, "B receives the KV value");
        await setTimeout(100);
      }
      const selections = (deviceId) => new URLSearchParams({ deviceId, userId, applicationId });
      async function readReadiness(node, deviceId) {
        const response = await fetch(`${node.base}/storage/selections?${selections(deviceId)}`, {
          headers: { Authorization: `Bearer ${management}` },
          signal: AbortSignal.timeout(15_000),
          redirect: "error",
        });
        assert.equal(response.status, 200);
        return (await response.json()).readiness;
      }
      const readinessFor = (entries, id) =>
        entries.find((entry) => entry.resourceId === id)?.readiness;
      const initialReadinessDeadline = Date.now() + 30_000;
      for (;;) {
        const aEntries = await readReadiness(a, aId);
        const bEntries = await readReadiness(b, bId);
        if (
          [selected.id, kv.id].every((id) => readinessFor(bEntries, id) === "synchronized") &&
          readinessFor(aEntries, overSql.id) === "local" &&
          readinessFor(aEntries, overKv.id) === "local" &&
          readinessFor(bEntries, overSql.id) === "pending" &&
          readinessFor(bEntries, overKv.id) === "pending"
        ) {
          break;
        }
        assert.ok(
          Date.now() < initialReadinessDeadline,
          "over-bound SQL and KV stay local on A and pending on B while selected and KV synchronize"
        );
        await setTimeout(100);
      }
      await a.stop();
      await b.stop();
      transferCommand("kv-check", replica(b, kv.id, "kv.redb"), "left", left);
      const kvLeft = `kv-a-${randomUUID()}`;
      const kvRight = `kv-b-${randomUUID()}`;
      transferCommand("kv-write", replica(a, kv.id, "kv.redb"), "from-a", kvLeft);
      transferCommand("kv-write", replica(b, kv.id, "kv.redb"), "from-b", kvRight);
      transferCommand("kv-reset", replica(a, overKv.id, "kv.redb"), "oversized", "reset");
      await restart();
      const reconnectDeadline = Date.now() + 65_000;
      while (
        !(
          await Promise.all(
            [a, b].flatMap((node) => [
              hasMarkers(replica(node, selected.id), marker, left, right),
              hasMarkers(replica(node, kv.id, "kv.redb"), kvLeft, kvRight),
            ])
          )
        ).every(Boolean)
      ) {
        assert.ok(Date.now() < reconnectDeadline, "SQL and KV edits converge after reconnect");
        await setTimeout(100);
      }
      const recoveryReadinessDeadline = Date.now() + 30_000;
      for (;;) {
        const aEntries = await readReadiness(a, aId);
        const bEntries = await readReadiness(b, bId);
        if (
          [selected.id, kv.id, overKv.id].every(
            (id) => readinessFor(bEntries, id) === "synchronized"
          ) &&
          readinessFor(aEntries, overSql.id) === "local" &&
          readinessFor(bEntries, overSql.id) === "pending"
        ) {
          break;
        }
        assert.ok(
          Date.now() < recoveryReadinessDeadline,
          "reset overKv synchronizes while overSql stays local on A and pending on B"
        );
        await setTimeout(100);
      }
      await a.stop();
      await b.stop();
      for (const node of [a, b]) {
        transferCommand("sql-check", replica(node, selected.id), marker, left, right);
        transferCommand(
          "kv-check",
          replica(node, kv.id, "kv.redb"),
          "from-a",
          kvLeft,
          "from-b",
          kvRight
        );
        transferCommand("kv-check", replica(node, overKv.id, "kv.redb"), "oversized", "reset");
      }
      console.log("Production native SQL and KV edits converged after restart");
      await restart();
      const readinessDeadline = Date.now() + 30_000;
      for (;;) {
        const entries = await readReadiness(b, bId);
        if (
          [selected.id, kv.id, overKv.id].every(
            (id) => readinessFor(entries, id) === "synchronized"
          )
        )
          break;
        assert.ok(Date.now() < readinessDeadline, "Joined Node verifies local SQL and KV exchange");
        await setTimeout(100);
      }
      assert.equal(readinessFor(await readReadiness(a, aId), overSql.id), "local");
      assert.equal(readinessFor(await readReadiness(b, bId), overSql.id), "pending");
      assert.ok((await readReadiness(a, bId)).every((entry) => entry.readiness === "unknown"));
      assert.ok((await readReadiness(b, aId)).every((entry) => entry.readiness === "unknown"));
      const lookup = `${b.base}/storage/databases/by-creation-key?creation_key=${creationKey}`;
      async function lookupStatus() {
        const response = await fetch(lookup, {
          headers: { Authorization: `Bearer ${owner}` },
          signal: AbortSignal.timeout(15_000),
        });
        await response.text();
        return response.status;
      }
      const lookupDeadline = Date.now() + 15_000;
      while (Date.now() < lookupDeadline && (await lookupStatus()) !== 200) await setTimeout(100);
      assert.equal(await lookupStatus(), 200);
      a.failAddressDiscovery();
      await storage(
        `/selections/${bId}/${userId}/${applicationId}/sql/${selected.id}`,
        management,
        "DELETE",
        undefined,
        204
      );
      const policyDeadline = Date.now() + 15_000;
      while (
        Date.now() < policyDeadline &&
        (a.addressFailures() === 0 || (await lookupStatus()) !== 404)
      ) {
        await setTimeout(100);
      }
      assert.ok(a.addressFailures() > 0, "A denied address discovery");
      assert.equal(
        await lookupStatus(),
        404,
        "B must apply deselection even without A address discovery"
      );
      return;
    }
    await setTimeout(250);
  }
  assert.fail("B did not receive the selected SQL value through native replication");
}

try {
  const cert = join(root, "cert.pem");
  const key = join(root, "key.pem");
  execFileSync(
    "openssl",
    [
      "req",
      "-x509",
      "-newkey",
      "ec",
      "-pkeyopt",
      "ec_paramgen_curve:P-256",
      "-nodes",
      "-subj",
      "/CN=Unified Join system test",
      "-addext",
      `subjectAltName=IP:${host}`,
      "-addext",
      "basicConstraints=critical,CA:FALSE",
      "-keyout",
      key,
      "-out",
      cert,
      "-days",
      "1",
    ],
    { stdio: "ignore" }
  );
  const pem = await readFile(cert);
  setDefaultCACertificates([pem.toString()]);
  const tls = { cert: pem, key: await readFile(key) };
  const a = await node("a", tls, cert);
  const b = await node("b", tls, cert);
  await status(a, "awaiting_choice");
  await status(b, "awaiting_choice");
  const liveness = await fetch(`${a.base}/health`);
  assert.equal(liveness.status, 200);
  assert.equal(await liveness.text(), "ok");
  const healthPaths = ["idp", "management", "device", "storage"].map((owner) => `/${owner}/health`);
  for (const path of healthPaths) {
    assert.equal((await fetch(`${a.base}${path}`)).status, 503, path);
  }
  const aCode = await a.code();
  const bCode = await b.code();
  await call(a, "/setup/node/choice", "create", aCode, 204);
  await status(a, "creating");
  await call(a, "/setup/node/create", { administrator, password }, aCode, 202);
  const ready = await status(a, "ready");
  for (const path of healthPaths) {
    assert.equal((await fetch(`${a.base}${path}`)).status, 200, path);
  }
  await call(b, "/setup/node/choice", "join", bCode, 204);
  await status(b, "joining");
  const action = (body, expected, code = bCode) => call(b, "/setup/join", body, code, expected);
  const prepare = {
    action: "prepare_unified",
    installation: a.base,
    name: "Receiving Device",
    address: b.base,
  };
  await action(prepare, 401, "");
  const prepared = await action(prepare);
  assert.equal(prepared.stage, "prepared");
  assert.equal(prepared.intent.installation, a.base);
  assert.equal(prepared.intent.issuer, ready.idp);
  assert.equal(prepared.intent.storage, ready.storage);
  assert.equal(prepared.intent.device, `${a.base}/device`);
  const tokenResponse = await fetch(`${ready.idp}/oauth2/token`, {
    method: "POST",
    redirect: "error",
    body: new URLSearchParams({
      grant_type: "password",
      client_id: ready.login_client.client_id,
      username: administrator,
      password,
      scope: "openid",
    }),
    signal: AbortSignal.timeout(15_000),
  });
  assert.equal(tokenResponse.status, 200);
  const { access_token: accessToken, iss } = await tokenResponse.json();
  assert.equal(iss, prepared.intent.issuer);
  const identityHeaders = {
    Authorization: `Bearer ${accessToken}`,
    Origin: b.origin,
  };
  const userInfo = await fetch(`${ready.idp}/userinfo`, {
    headers: identityHeaders,
    redirect: "error",
    signal: AbortSignal.timeout(15_000),
  });
  assert.equal(userInfo.status, 200);
  const { sub: userId } = await userInfo.json();
  assert.ok(userId);
  await action({ action: "request", accessToken }, 409);
  const pending = await action({
    action: "request",
    accessToken,
    trustedInstallation: a.base,
  });
  assert.equal(pending.stage, "pending");
  assert.deepEqual(await call(b, "/setup/join"), { stage: "setup" });
  await b.stop();
  b.start();
  await status(b, "joining");
  assert.deepEqual(await action({ action: "resume" }), pending);
  await action({ action: "approve", accessToken }, 401, "");
  const exchange = await fetch(`${ready.idp}/oauth2/token`, {
    method: "POST",
    redirect: "error",
    signal: AbortSignal.timeout(15_000),
    body: new URLSearchParams({
      grant_type: "urn:ietf:params:oauth:grant-type:token-exchange",
      client_id: ready.login_client.client_id,
      resource: prepared.intent.device,
      subject_token: accessToken,
      subject_token_type: "urn:ietf:params:oauth:token-type:access_token",
    }),
  });
  assert.equal(exchange.status, 200);
  const deviceToken = (await exchange.json()).access_token;
  let approved;
  if (transfer) {
    const pairing = `${prepared.intent.device}/devices/pairings/${pending.deviceId}`;
    const auth = { Authorization: `Bearer ${deviceToken}` };
    const payload = await fetch(`${pairing}/payload`, {
      headers: auth,
      signal: AbortSignal.timeout(15_000),
    });
    assert.equal(payload.status, 200);
    await b.stop();
    const signature = execFileSync(
      join(dirname(binary), "examples/sign-join-test-approval"),
      [b.data, (await payload.json()).payload],
      { encoding: "utf8", timeout: 15_000 }
    ).trim();
    const externalApproval = await fetch(`${pairing}/approve`, {
      method: "POST",
      headers: { ...auth, "Content-Type": "application/json" },
      body: JSON.stringify({ signature }),
      signal: AbortSignal.timeout(15_000),
    });
    assert.equal(externalApproval.status, 200);
    b.start();
    await status(b, "joining");
    assert.deepEqual(await call(b, "/setup/join"), { stage: "setup" });
    approved = await action({ action: "resume" });
  } else {
    approved = await action({ action: "approve", accessToken });
  }
  assert.equal(approved.stage, "approved");
  assert.equal(approved.deviceId, pending.deviceId);
  assert.equal(approved.publicKey, pending.publicKey);
  assert.equal((await status(b, "ready")).idp, ready.idp);
  assert.equal((await fetch(`${b.base}/health`)).status, 200);
  for (const path of healthPaths) {
    const expected = path === "/storage/health" ? 200 : 503;
    assert.equal((await fetch(`${b.base}${path}`)).status, expected, path);
  }
  assert.equal((await fetch(`${b.base}/idp/not-a-route`)).status, 404);
  const devices = await fetch(`${prepared.intent.device}/devices`, {
    headers: { Authorization: `Bearer ${deviceToken}` },
    redirect: "error",
    signal: AbortSignal.timeout(15_000),
  });
  assert.equal(devices.status, 200);
  const inventory = await devices.json();
  const record = inventory.find((item) => item.id === approved.deviceId);
  assert.equal(record?.state, "approved");
  assert.equal(record.publicKey, approved.publicKey);
  if (transfer) {
    const accepting = inventory.find((item) => item.publicKey === ready.accepting_public_key);
    assert.ok(accepting, "approved source Device");
    await b.stop();
    b.start();
    const local = await status(b, "ready");
    assert.equal(local.idp, ready.idp);
    assert.equal(local.storage, `${b.base}/storage`, "joined apps must use local Storage");
    await call(
      b,
      "/storage/databases/by-creation-key?creation_key=missing",
      undefined,
      undefined,
      401
    );
    await call(b, "/storage/openapi.json", undefined, undefined, 404);
    await checkNativeTransfer(a, b, ready, accessToken, userId, accepting.id, approved.deviceId);
  } else {
    await b.stop();
    await a.stop();
    b.start();
    const retained = await status(b, "ready");
    assert.equal(retained.idp, ready.idp);
    assert.equal(retained.storage, `${b.base}/storage`);
    assert.equal(retained.login_client, undefined);
    assert.deepEqual(await call(b, "/setup/join"), approved);
    for (const path of [
      "/idp/.well-known/openid-configuration",
      "/management/openapi.json",
      "/storage/openapi.json",
    ]) {
      await call(b, path, undefined, undefined, 404);
    }
    console.log("Production Unified Create → Join → Approve → restart passed");
  }
} finally {
  for (const stop of cleanup.reverse()) await stop();
  await rm(root, { recursive: true, force: true });
}
