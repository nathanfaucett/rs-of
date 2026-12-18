import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join, resolve } from "node:path";

const fixturesPath = resolve(import.meta.dirname, "fixtures");
// The fixture URL has no host that matters: path parsing only.
const fixtureOrigin = "http://fixture.invalid";

const routes = new Map([
  ["/", "login.html"],
  ["/login", "login.html"],
  ["/deferred-login", "deferred-login.html"],
  ["/autocomplete-login", "autocomplete-login.html"],
  ["/csp-login", "csp-login.html"],
]);

/** Policy of the protected page: the in-page extension UI must not need page scripts. */
export const strictContentSecurityPolicy = [
  "default-src 'none'",
  "script-src 'self'",
  "style-src 'self'",
  "img-src 'self' data:",
  "form-action 'self'",
  "base-uri 'none'",
  "frame-ancestors 'none'",
].join("; ");

const strictContentSecurityPolicyPages = new Set(["csp-login.html"]);

export type FixtureServer = { origin: string; stop: () => Promise<void> };

/** Serves the fixture pages on one loopback port. No other network is used. */
export async function startFixtureServer(): Promise<FixtureServer> {
  const server = createServer(async (request, response) => {
    const file = routes.get(new URL(request.url ?? "/", fixtureOrigin).pathname);
    if (!file) {
      response.writeHead(404, { "content-type": "text/plain; charset=utf-8" });
      response.end("No such fixture page");
      return;
    }
    try {
      const body = await readFile(join(fixturesPath, file));
      response.writeHead(200, {
        "content-type": "text/html; charset=utf-8",
        ...(strictContentSecurityPolicyPages.has(file)
          ? { "content-security-policy": strictContentSecurityPolicy }
          : {}),
      });
      response.end(body);
    } catch {
      response.writeHead(500, { "content-type": "text/plain; charset=utf-8" });
      response.end("The fixture page failed to load");
    }
  });

  await new Promise<void>((listenDone) => {
    server.listen(0, "127.0.0.1", listenDone);
  });
  const address = server.address();
  if (typeof address !== "object" || address === null) {
    throw new Error("The fixture server did not bind a loopback port");
  }
  return {
    origin: `http://127.0.0.1:${address.port}`,
    stop: () =>
      new Promise<void>((stopDone, stopFailed) => {
        server.closeAllConnections();
        server.close((error) => (error ? stopFailed(error) : stopDone()));
      }),
  };
}
