import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { request } from "node:http";
import { createServer } from "node:https";
import { createServer as tcpServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout } from "node:timers/promises";
import { setDefaultCACertificates } from "node:tls";

const binary = resolve(process.argv[2] ?? "target/debug/unified-server");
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
  const proxy = createServer(tls, (incoming, outgoing) => {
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
    origin,
    start,
    stop,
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
  const aCode = await a.code();
  const bCode = await b.code();
  await call(a, "/setup/node/choice", "create", aCode, 204);
  await status(a, "creating");
  await call(a, "/setup/node/create", { administrator, password }, aCode, 202);
  const ready = await status(a, "ready");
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
  const identityHeaders = { Authorization: `Bearer ${accessToken}`, Origin: b.origin };
  const userInfo = await fetch(`${ready.idp}/userinfo`, {
    headers: identityHeaders,
    redirect: "error",
    signal: AbortSignal.timeout(15_000),
  });
  assert.equal(userInfo.status, 200);
  assert.ok((await userInfo.json()).sub);
  await action({ action: "request", accessToken }, 409);
  const pending = await action({ action: "request", accessToken, trustedInstallation: a.base });
  assert.equal(pending.stage, "pending");
  assert.deepEqual(await call(b, "/setup/join"), { stage: "setup" });
  await b.stop();
  b.start();
  await status(b, "joining");
  assert.deepEqual(await action({ action: "resume" }), pending);
  await action({ action: "approve", accessToken }, 401, "");
  const approved = await action({ action: "approve", accessToken });
  assert.equal(approved.stage, "approved");
  assert.equal(approved.deviceId, pending.deviceId);
  assert.equal((await status(b, "ready")).idp, ready.idp);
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
  const devices = await fetch(`${prepared.intent.device}/devices`, {
    headers: { Authorization: `Bearer ${deviceToken}` },
    redirect: "error",
    signal: AbortSignal.timeout(15_000),
  });
  assert.equal(devices.status, 200);
  const record = (await devices.json()).find((item) => item.id === approved.deviceId);
  assert.equal(record?.state, "approved");
  assert.equal(record.publicKey, approved.publicKey);
  await b.stop();
  await a.stop();
  b.start();
  const retained = await status(b, "ready");
  assert.equal(retained.idp, ready.idp);
  assert.equal(retained.storage, ready.storage);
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
} finally {
  for (const stop of cleanup.reverse()) await stop();
  await rm(root, { recursive: true, force: true });
}
