import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, join, normalize } from "node:path";

/** Serves the built apps from one origin under their published paths, like the Pages site. */
const types = {
  ".css": "text/css",
  ".html": "text/html",
  ".js": "text/javascript",
  ".json": "application/json",
  ".svg": "image/svg+xml",
  ".wasm": "application/wasm",
  ".webmanifest": "application/manifest+json",
};
const apps = join(import.meta.dirname, "../..");

createServer(async (request, response) => {
  const path = normalize(decodeURIComponent(new URL(request.url, "http://localhost").pathname));
  const [, app, ...rest] = path.split("/");
  if (app !== "password-manager" && app !== "logger") return response.writeHead(404).end();
  const build = join(apps, app, "build");
  const file = join(build, ...rest);
  const found = await readFile(file).catch(() => undefined);
  const body = found ?? (await readFile(join(build, "index.html")));
  response
    .writeHead(200, {
      "content-type": found ? (types[extname(file)] ?? "application/octet-stream") : "text/html",
    })
    .end(request.method === "HEAD" ? undefined : body);
}).listen(Number(process.env.PORT), "127.0.0.1");
