import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { connect } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "node:tls";

const host = "127.0.0.1";
const basePort = Number(process.env.OF_SYNC_PORT_BASE ?? "18420");
const root = await mkdtemp(join(tmpdir(), "of-browser-https-"));
const servers = [];
const sockets = new Set();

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
      "/CN=OF browser test",
      "-addext",
      `subjectAltName=IP:${host}`,
      "-addext",
      "basicConstraints=critical,CA:FALSE",
      "-days",
      "1",
      "-keyout",
      key,
      "-out",
      cert,
    ],
    { stdio: "ignore" }
  );
  const tls = { cert: await readFile(cert), key: await readFile(key) };
  const origins = {};
  for (const [offset, name] of [
    "NODE",
    "MANAGEMENT",
    "APP",
    "JOINED_NODE",
    "JOINED_MANAGEMENT",
  ].entries()) {
    // Terminate TLS without changing HTTP, including WebSocket upgrades and event streams.
    const server = createServer(tls, (socket) => {
      socket.on("error", () => socket.destroy());
      // Wait for request bytes before sending a gateway response. Some clients
      // treat an early response as a closed connection, not an HTTP 502.
      socket.once("data", (first) => {
        socket.pause();
        const upstream = connect(basePort + offset, host);
        socket.on("close", () => upstream.destroy());
        upstream.once("connect", () => {
          upstream.write(first);
          socket.pipe(upstream).pipe(socket);
        });
        upstream.on("error", (error) => {
          if (error.code === "ECONNREFUSED" && !socket.destroyed) {
            socket.end(
              "HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
            );
          } else {
            socket.destroy();
          }
        });
      });
    });
    server.on("connection", (socket) => {
      sockets.add(socket);
      socket.on("close", () => sockets.delete(socket));
    });
    server.listen(0, host);
    await once(server, "listening");
    servers.push(server);
    origins[`OF_SYNC_${name}_ORIGIN`] = `https://${host}:${server.address().port}`;
  }
  const child = spawn(
    "playwright",
    ["test", "--config", "playwright.sync.config.ts", ...process.argv.slice(2)],
    {
      stdio: "inherit",
      env: {
        ...process.env,
        ...origins,
        OF_APP_ENV_DIR: root,
        RUST_LOG: process.env.RUST_LOG ?? "warn",
        SSL_CERT_FILE: cert,
        NODE_EXTRA_CA_CERTS: cert,
      },
    }
  );
  const terminate = () => child.kill("SIGTERM");
  process.once("SIGTERM", terminate);
  try {
    const [code] = await once(child, "exit");
    process.exitCode = code ?? 1;
  } finally {
    process.removeListener("SIGTERM", terminate);
  }
} finally {
  for (const socket of sockets) socket.destroy();
  await Promise.all(servers.map((server) => new Promise((done) => server.close(done))));
  await rm(root, { recursive: true, force: true });
}
