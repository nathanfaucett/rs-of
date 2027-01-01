import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer, request as httpRequest, type IncomingMessage } from "node:http";
import { connect, type Socket } from "node:net";
import { createInterface } from "node:readline";
import { test as base } from "@playwright/test";
import { managementOrigin, nodeOrigin, nodePort, repositoryRoot } from "./sync-test-config.js";

type Process = "idp" | "management" | "device" | "storage" | "node";

interface SeparateServices {
  start(name: Process): Promise<void>;
  stop(name: Process): Promise<void>;
  /** Stops a process while Storage has an open sync session, which then continues. */
  stopDuringSync(name: Process): Promise<void>;
}

/** A User that the deployment creates. */
export const separateUser = { name: "administrator", password: "user-password" };

/** The four services and their Node as separate processes, behind one public origin. */
export const test = base.extend<{ services: SeparateServices }>({
  // biome-ignore lint/correctness/noEmptyPattern: Playwright reads the fixture names from it.
  services: async ({}, use) => {
    const deployment = spawn(
      "cargo",
      ["test", "--locked", "--quiet", "-p", "idp-unified", "--test", "services_on_a_node"],
      {
        cwd: repositoryRoot,
        env: {
          ...process.env,
          OF_TEST_PROCESS: "deployment",
          OF_PUBLIC_ORIGIN: nodeOrigin,
          OF_UI_ORIGIN: managementOrigin,
        },
        stdio: ["pipe", "pipe", "inherit"],
      }
    );
    const exited = once(deployment, "exit");
    const lines = createInterface({ input: deployment.stdout })[Symbol.asyncIterator]();
    const reply = async (start: string) => {
      for (;;) {
        const { done, value } = await lines.next();
        if (done) throw new Error(`The deployment stopped before it answered: ${start}`);
        if (value.startsWith(start)) return value.slice(start.length);
      }
    };
    const command = async (line: string) => {
      deployment.stdin.write(`${line}\n`);
      await reply(`done ${line}`);
    };

    const sockets = new Set<Socket>();
    let duringSync: (() => Promise<void>) | undefined;
    let ready: { addresses: Record<string, string>; loginClient: string } | undefined;
    const target = ({ url = "/" }: IncomingMessage) => {
      const [host, port] = (ready?.addresses[url.split("/")[1] ?? ""] ?? "").split(":");
      return host && port ? { host, port: Number(port) } : undefined;
    };
    const ingress = createServer((request, response) => {
      if (request.url === "/setup/node") {
        response.setHeader("access-control-allow-origin", "*");
        response.end(
          JSON.stringify({
            state: "ready",
            idp: `${nodeOrigin}/idp`,
            storage: `${nodeOrigin}/storage`,
            login_client: { client_id: ready?.loginClient, scopes: ["openid"] },
          })
        );
        return;
      }
      const upstream = target(request);
      if (!upstream) {
        response.writeHead(404).end();
        return;
      }
      const { method, url, headers } = request;
      const forwarded = httpRequest({ ...upstream, method, path: url, headers }, (answer) => {
        response.writeHead(answer.statusCode ?? 502, answer.headers);
        answer.pipe(response);
      });
      forwarded.on("error", () => {
        if (response.headersSent) response.destroy();
        else response.writeHead(502).end();
      });
      response.on("close", () => forwarded.destroy());
      request.pipe(forwarded);
    });
    ingress.on("upgrade", (request, socket: Socket, head) => {
      const upstream = target(request);
      if (!upstream) {
        socket.destroy();
        return;
      }
      const service = connect(upstream);
      const close = () => {
        socket.destroy();
        service.destroy();
      };
      for (const side of [socket, service]) side.on("error", close).on("close", close);
      service.on("connect", () => {
        const headers = request.rawHeaders.reduce(
          (text, value, index) => text + value + (index % 2 ? "\r\n" : ": "),
          ""
        );
        service.write(`${request.method} ${request.url} HTTP/1.1\r\n${headers}\r\n`);
        service.write(head);
        socket.pipe(service).pipe(socket);
        const interrupt = duringSync;
        duringSync = undefined;
        if (!interrupt) return;
        // Each answer needs a request first: the upgrade, the greeting, the accepted session.
        let answers = 0;
        service.on("data", () => {
          answers += 1;
          if (answers !== 3) return;
          socket.unpipe(service);
          socket.pause();
          void interrupt().then(() => socket.pipe(service));
        });
      });
    });
    ingress.on("connection", (socket) => {
      sockets.add(socket);
      socket.on("close", () => sockets.delete(socket));
    });

    try {
      ready = JSON.parse(await reply("ready "));
      ingress.listen(nodePort, "127.0.0.1");
      await once(ingress, "listening");
      await use({
        start: (name) => command(`start ${name}`),
        stop: (name) => command(`stop ${name}`),
        stopDuringSync: (name) =>
          new Promise((resolve, reject) => {
            duringSync = () => command(`stop ${name}`).then(resolve, reject);
          }),
      });
    } finally {
      deployment.stdin.end();
      for (const socket of sockets) socket.destroy();
      ingress.close();
      await exited;
    }
  },
});
