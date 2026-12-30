import type { FileSystem, SyncTransport } from "@ofsdk/file-system";
import type { Database } from "@ofsdk/sql";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ApplicationSdk } from "./index.js";

const values = new Map<string, string>();
const metadata = {
  issuer: "https://installation.test",
  authorization_endpoint: "https://node.test/idp/oauth2/authorize",
  token_endpoint: "https://node.test/idp/oauth2/token",
  userinfo_endpoint: "https://node.test/idp/userinfo",
  end_session_endpoint: "https://node.test/idp/logout",
};
let subject = "alice";
let fileWatermark = 0;
const service = vi.fn(async (input: URL | RequestInfo, _init?: RequestInit) => {
  const url = String(input);
  if (url.endsWith("/.well-known/openid-configuration")) return Response.json(metadata);
  if (url.endsWith("/userinfo")) return Response.json({ sub: subject });
  if (url.includes("/oauth2/client/"))
    return Response.json({
      client_id: decodeURIComponent(url.split("/oauth2/client/")[1] ?? ""),
      application: { uri: "app.test" },
    });
  if (url.endsWith("/oauth2/token"))
    return Response.json({
      access_token: "access",
      refresh_token: "refresh",
      expires_in: 3600,
    });
  if (url === "https://files.test/storage/filesystems")
    return Response.json(
      _init?.method === "POST"
        ? { id: "created", name: "Vault" }
        : [{ id: "fs-one", name: "Vault" }]
    );
  if (url === "https://files.test/storage/filesystems/fs-one/changes")
    return new Response(String(fileWatermark));
  if (url === "https://files.test/storage/filesystems/by-name")
    return Response.json({ id: "fs-one", name: "Diary images" });
  throw new Error("Unexpected service request");
});
const options = (clientId: string | null = "web") => ({
  idpBaseUrl: "https://node.test/idp",
  storageBaseUrl: "https://files.test/storage",
  client: {
    ...(clientId === null ? {} : { clientId }),
    redirectUri: "https://app.test/callback",
    responseType: "code",
    registration: {
      redirectUris: ["https://app.test/callback"],
      application: { uri: "app.test", name: "Example" },
      scope: "openid offline",
      tokenEndpointAuthMethod: "none" as const,
    },
  },
  fetch: service,
  disableNativeRequests: true,
});
beforeEach(() => {
  fileWatermark = 0;
  values.clear();
  subject = "alice";
  service.mockClear();
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), {
      location: { href: "https://app.test/", origin: "https://app.test" },
      localStorage: {
        get length() {
          return values.size;
        },
        key: (i: number) => [...values.keys()][i] ?? null,
        getItem: (key: string) => values.get(key) ?? null,
        setItem: (key: string, value: string) => values.set(key, value),
        removeItem: (key: string) => values.delete(key),
      },
    })
  );
});
afterEach(() => vi.unstubAllGlobals());
async function callback(sdk: ApplicationSdk) {
  const url = await sdk.getAuthorizationUrl();
  return new URL(`https://app.test/callback?code=one&state=${url.searchParams.get("state")}`);
}
it("uses the IdP-issued client ID across onboarding, reload, refresh, and real Storage exchange", async () => {
  const dynamic = options(null);
  const first = new ApplicationSdk(dynamic);
  const authorization = await first.getAuthorizationUrl();
  expect(authorization.searchParams.has("client_id")).toBe(false);
  expect(authorization.searchParams.get("application_id")).toBe("app.test");
  expect(service).toHaveBeenCalledTimes(1);
  const url = new URL("https://app.test/callback");
  url.search = new URLSearchParams({
    code: "once",
    state: authorization.searchParams.get("state") ?? "",
    iss: metadata.issuer,
    client_id: "generated-client",
  }).toString();
  const returning = new ApplicationSdk(dynamic);
  await returning.handleSigninCallback(url);
  expect(returning.session.identity?.clientId).toBe("generated-client");
  const reload = new ApplicationSdk(dynamic);
  await reload.restore();
  expect(reload.session.identity?.clientId).toBe("generated-client");
  const snapshot = reload.session;
  vi.spyOn(Date, "now").mockReturnValue(Date.now() + 3600000);
  try {
    await expect(reload.storage().listFileSystems()).resolves.toEqual([
      { id: "fs-one", name: "Vault" },
    ]);
    expect(reload.session).toBe(snapshot);
    const grants = service.mock.calls
      .filter(([url]) => String(url).endsWith("/oauth2/token"))
      .map(([, init]) => new URLSearchParams(init?.body as string));
    expect(grants.map((body) => body.get("grant_type"))).toEqual([
      "authorization_code",
      "refresh_token",
      "urn:ietf:params:oauth:grant-type:token-exchange",
    ]);
    expect(grants.every((body) => body.get("client_id") === "generated-client")).toBe(true);
  } finally {
    vi.restoreAllMocks();
  }
});

it.each(["restore", "storage"])(
  "rejects server-owned Application mismatches in established %s contexts",
  async (operation) => {
    let mismatch: boolean = false;
    const controlled = vi.fn(async (input: URL | RequestInfo, init?: RequestInit) => {
      if (mismatch && String(input).includes("/oauth2/client/"))
        return Response.json({
          client_id: "web",
          application: { uri: "other.test" },
        });
      return service(input, init);
    });
    const configured = { ...options(), fetch: controlled };
    const sdk = new ApplicationSdk(configured);
    await sdk.handleSigninCallback(await callback(sdk));
    const access = sdk.storage();
    mismatch = true;
    if (operation === "restore") {
      const reload = new ApplicationSdk(configured);
      await expect(reload.restore()).rejects.toThrow("identity");
      expect(reload.session.status).toBe("ended");
      expect(reload.session.identity).toBeUndefined();
    } else {
      await expect(access.listFileSystems()).rejects.toThrow("ended");
      expect(sdk.session.status).toBe("ended");
      expect(sdk.session.identity).toBeUndefined();
    }
    expect(controlled.mock.calls.some(([url]) => String(url).includes("/filesystems"))).toBe(false);
    expect([...values.keys()].some((key) => key.endsWith(":response"))).toBe(false);
  }
);

it("establishes a verified identity across full-page redirect and reload, keeping Application, client and issuer distinct", async () => {
  const first = new ApplicationSdk(options());
  const url = await callback(first);
  const returning = new ApplicationSdk(options());
  await returning.handleSigninCallback(url);
  expect(returning.session).toMatchObject({
    status: "authenticated",
    identity: {
      issuer: "https://installation.test",
      subject: "alice",
      application: "app.test",
      clientId: "web",
    },
  });
  expect(JSON.stringify(returning.session)).not.toContain("access");
  const reload = new ApplicationSdk(options());
  await reload.restore();
  expect(reload.session).toMatchObject({
    status: "authenticated",
    identity: { subject: "alice" },
  });
});

it.each(["", "?code=one", "?code=one&state=unknown", "#access_token=untrusted"])(
  "does not authenticate an invalid/no-op callback %s",
  async (query) => {
    const sdk = new ApplicationSdk(options());
    await expect(
      sdk.handleSigninCallback(new URL(`https://app.test/callback${query}`))
    ).rejects.toThrow("callback");
    expect(sdk.session.status).toBe("unauthenticated");
    expect(service.mock.calls.some(([url]) => String(url).endsWith("/userinfo"))).toBe(false);
  }
);
it("isolates tokens and PKCE across clients on the same authority, including scoped clearing", async () => {
  const a = new ApplicationSdk(options("a"));
  const pendingA = await callback(a);
  const b = new ApplicationSdk(options("b"));
  await expect(b.handleSigninCallback(pendingA)).rejects.toThrow("callback");
  await a.handleSigninCallback(pendingA);
  const reloadB = new ApplicationSdk(options("b"));
  await reloadB.restore();
  expect(reloadB.session.status).toBe("unauthenticated");
  const b2 = new ApplicationSdk(options("b"));
  await b2.handleSigninCallback(await callback(b2));
  await a.signout();
  const reload = new ApplicationSdk(options("b"));
  await reload.restore();
  expect(reload.session.status).toBe("authenticated");
});
it("refreshes through OIDC without retiring the same verified context, but ends a changed User", async () => {
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const snapshot = sdk.session;
  const storage = sdk.storage();
  const list = () => storage.listFileSystems();
  vi.spyOn(Date, "now").mockReturnValue(Date.now() + 3600000);
  try {
    await expect(list()).resolves.toEqual([{ id: "fs-one", name: "Vault" }]);
    expect(sdk.session).toBe(snapshot);
    expect(
      service.mock.calls.some(
        ([, init]) =>
          new URLSearchParams(init?.body as string).get("grant_type") === "refresh_token"
      )
    ).toBe(true);
    subject = "bob";
    await expect(list()).rejects.toThrow("ended");
    expect(sdk.session.status).toBe("ended");
    await expect(list()).rejects.toThrow("ended");
  } finally {
    vi.restoreAllMocks();
  }
});
it("retries stale userinfo after overlapping same-User renewal without retiring persisted authentication", async () => {
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const storage = sdk.storage();
  const snapshot = sdk.session;
  let release!: (response: Response) => void;
  const held = new Promise<Response>((resolve) => {
    release = resolve;
  });
  service.mockImplementationOnce(() => held);
  const first = storage.listFileSystems();
  await vi.waitFor(() => expect(service.mock.results.at(-1)?.value).toBe(held));
  const date = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 3600000);
  try {
    await expect(storage.listFileSystems()).resolves.toEqual([{ id: "fs-one", name: "Vault" }]);
    release(Response.json({ sub: "alice" }));
    await expect(first).resolves.toEqual([{ id: "fs-one", name: "Vault" }]);
    expect(sdk.session).toBe(snapshot);
    const reload = new ApplicationSdk(options());
    await reload.restore();
    expect(reload.session.identity?.subject).toBe("alice");
  } finally {
    date.mockRestore();
  }
});
it.each([200, 401])(
  "does not retry stale userinfo (%s) or read replacement credentials after disposal",
  async (status) => {
    const oldFetch = vi.fn((url: URL | RequestInfo, init?: RequestInit) => service(url, init));
    const sdk = new ApplicationSdk({ ...options(), fetch: oldFetch });
    await sdk.handleSigninCallback(await callback(sdk));
    let release!: (response: Response) => void;
    const held = new Promise<Response>((resolve) => {
      release = resolve;
    });
    oldFetch.mockImplementationOnce(() => held);
    const pending = sdk.storage().listFileSystems();
    const rejected = expect(pending).rejects.toThrow("ended");
    await vi.waitFor(() => expect(oldFetch.mock.results.at(-1)?.value).toBe(held));
    sdk.dispose();
    subject = "bob";
    const replacement = new ApplicationSdk({
      ...options(),
      fetch: async (url, init) => {
        if (new URLSearchParams(init?.body as string).get("grant_type") === "authorization_code")
          return Response.json({
            access_token: "replacement-token",
            refresh_token: "replacement-refresh",
            expires_in: 3600,
          });
        return service(url, init);
      },
    });
    await replacement.handleSigninCallback(await callback(replacement));
    const snapshot = replacement.session;
    const persisted = [...values];
    const requests = oldFetch.mock.calls.length;
    const reads = vi.spyOn(window.localStorage, "getItem");
    try {
      release(status === 200 ? Response.json({ sub: "alice" }) : new Response(null, { status }));
      await rejected;
      expect(oldFetch).toHaveBeenCalledTimes(requests);
      expect(reads).not.toHaveBeenCalled();
      expect([...values]).toEqual(persisted);
      expect(replacement.session).toBe(snapshot);
      expect(replacement.session.identity?.subject).toBe("bob");
      expect(sdk.session.status).toBe("disposed");
    } finally {
      reads.mockRestore();
    }
    await expect(replacement.storage().listFileSystems()).resolves.toEqual([
      { id: "fs-one", name: "Vault" },
    ]);
    const reload = new ApplicationSdk(options());
    await reload.restore();
    expect(reload.session.identity?.subject).toBe("bob");
  }
);
it("exchanges only the exact userinfo-verified token and retires a rotated different User before Storage", async () => {
  let issued = 0;
  const exchanged: string[] = [];
  const verified: string[] = [];
  const controlled = async (url: URL | RequestInfo, init?: RequestInit) => {
    const grant = new URLSearchParams(init?.body as string);
    if (String(url).endsWith("/userinfo")) {
      const token = new Headers(init?.headers).get("Authorization")?.slice(7) ?? "";
      verified.push(token);
      return Response.json({
        sub: token === "token-4" ? "bob" : "alice",
      });
    }
    if (grant.get("grant_type") === "urn:ietf:params:oauth:grant-type:token-exchange") {
      exchanged.push(grant.get("subject_token") ?? "");
      return Response.json({ access_token: "storage-token" });
    }
    if (String(url).endsWith("/oauth2/token"))
      return Response.json({
        access_token: `token-${++issued}`,
        refresh_token: "refresh",
        expires_in: 1,
      });
    return service(url, init);
  };
  const sdk = new ApplicationSdk({ ...options(), fetch: controlled });
  await sdk.handleSigninCallback(await callback(sdk));
  const storage = sdk.storage();
  await storage.listFileSystems();
  expect(exchanged).toEqual([verified.at(-1)]);
  expect(exchanged).toEqual(["token-3"]);
  await expect(storage.listFileSystems()).rejects.toThrow("ended");
  expect(sdk.session.status).toBe("ended");
  expect(exchanged).toEqual(["token-3"]);
});
it("clears local credentials and notifies before failed provider discovery, without purging another client", async () => {
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const reload = new ApplicationSdk(options());
  // No discovery cache in this runtime: signing out must not await it to clear local state.
  const notifications: string[] = [];
  reload.subscribe((session) => notifications.push(session.status));
  service.mockRejectedValueOnce(new Error("offline with confidential details"));
  const ending = reload.signout({ provider: true });
  expect(reload.session.status).toBe("ended");
  expect(notifications).toEqual(["initializing", "ended"]);
  expect(await ending).toEqual({ providerLogout: "failed" });
  const next = new ApplicationSdk(options());
  await next.restore();
  expect(next.session.status).toBe("unauthenticated");
});
it("unsubscribes and disposes idempotently; a late callback cannot revive or persist a retired session", async () => {
  const sdk = new ApplicationSdk(options());
  const url = await callback(sdk);
  const listener = vi.fn();
  const unsubscribe = sdk.subscribe(listener);
  unsubscribe();
  let release!: (response: Response) => void;
  const held = new Promise<Response>((resolve) => {
    release = resolve;
  });
  service.mockImplementationOnce(() => held);
  const pending = sdk.handleSigninCallback(url);
  const rejected = expect(pending).rejects.toThrow("callback");
  await vi.waitFor(() =>
    expect(service.mock.calls.some(([url]) => String(url).endsWith("/oauth2/token"))).toBe(true)
  );
  sdk.dispose();
  sdk.dispose();
  release(Response.json({ access_token: "late", expires_in: 3600 }));
  await rejected;
  expect(listener).toHaveBeenCalledTimes(1);
  expect(sdk.session.status).toBe("disposed");
  const next = new ApplicationSdk(options());
  await next.restore();
  expect(next.session.status).toBe("unauthenticated");
});
it("does not erase a verified context on transient userinfo failure, but rejects failed identity establishment", async () => {
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const storage = sdk.storage();
  const list = () => storage.listFileSystems();
  const snapshot = sdk.session;
  service.mockRejectedValueOnce(new Error("temporary outage"));
  await expect(list()).rejects.toThrow("identity");
  expect(sdk.session).toBe(snapshot);
  await expect(list()).resolves.toEqual([{ id: "fs-one", name: "Vault" }]);
  const failing = new ApplicationSdk(options("other"));
  const url = await callback(failing);
  service.mockResolvedValueOnce(Response.json({ access_token: "unverified", expires_in: 3600 }));
  service.mockResolvedValueOnce(Response.json({ name: "Not an identity" }));
  await expect(failing.handleSigninCallback(url)).rejects.toThrow("callback");
  expect(failing.session.status).not.toBe("authenticated");
});
it("allows concurrent expiry handling in the same context without terminating authentication", async () => {
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const storage = sdk.storage();
  const list = () => storage.listFileSystems();
  const snapshot = sdk.session;
  vi.spyOn(Date, "now").mockReturnValue(Date.now() + 3600000);
  try {
    await expect(Promise.all([list(), list()])).resolves.toEqual([
      [{ id: "fs-one", name: "Vault" }],
      [{ id: "fs-one", name: "Vault" }],
    ]);
    expect(sdk.session).toBe(snapshot);
  } finally {
    vi.restoreAllMocks();
  }
});
it("does not accept credentials substituted into a code callback even with a known pending state", async () => {
  const sdk = new ApplicationSdk(options());
  const url = await callback(sdk);
  url.searchParams.delete("code");
  url.searchParams.set("access_token", "substituted");
  url.searchParams.set("expires_in", "3600");
  await expect(sdk.handleSigninCallback(url)).rejects.toThrow("callback");
  expect(sdk.session.status).not.toBe("authenticated");
});
it("retires existing handles when restoration finds credentials missing", async () => {
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const storage = sdk.storage();
  const list = () => storage.listFileSystems();
  values.clear();
  await sdk.restore();
  expect(sdk.session.status).toBe("ended");
  await expect(list()).rejects.toThrow("ended");
});
it("isolates a late refresh from a new sign-in after disposal", async () => {
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const storage = sdk.storage();
  const list = () => storage.listFileSystems();
  vi.spyOn(Date, "now").mockReturnValue(Date.now() + 3600000);
  let release!: (response: Response) => void;
  const held = new Promise<Response>((resolve) => {
    release = resolve;
  });
  service.mockImplementationOnce(() => held);
  const pending = list();
  const rejected = expect(pending).rejects.toThrow();
  await vi.waitFor(() =>
    expect(
      service.mock.calls.some(
        ([, init]) =>
          new URLSearchParams(init?.body as string).get("grant_type") === "refresh_token"
      )
    ).toBe(true)
  );
  sdk.dispose();
  const next = new ApplicationSdk(options());
  await next.handleSigninCallback(await callback(next));
  const snapshot = next.session;
  release(Response.json({ access_token: "obsolete", expires_in: 3600 }));
  await rejected;
  expect(next.session).toBe(snapshot);
  const reload = new ApplicationSdk(options());
  await reload.restore();
  expect(reload.session.status).toBe("authenticated");
  expect([...values.values()].join("")).not.toContain("obsolete");
  vi.restoreAllMocks();
});
it("preserves immutable configuration and emits no sensitive sign-in diagnostics", async () => {
  const configured = options();
  const sdk = new ApplicationSdk(configured);
  configured.client.clientId = "changed";
  const debug = vi.spyOn(console, "debug");
  const assign = vi.fn();
  window.location.assign = assign;
  try {
    await sdk.signin();
    expect(assign).toHaveBeenCalledOnce();
    const url = new URL(assign.mock.calls[0]?.[0] ?? "");
    expect(url.searchParams.get("client_id")).toBe("web");
    expect(url.pathname).toBe("/idp/oauth2/authorize");
    expect(
      (
        JSON.parse(url.searchParams.get("registration") ?? "null") as {
          application: { uri: string };
        }
      ).application.uri
    ).toBe("app.test");
    expect(debug).not.toHaveBeenCalled();
  } finally {
    vi.restoreAllMocks();
  }
});
it("retains authentication on userinfo authorization denial but ends it on unauthorized credentials", async () => {
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const storage = sdk.storage();
  const list = () => storage.listFileSystems();
  const snapshot = sdk.session;
  service.mockResolvedValueOnce(new Response(null, { status: 403 }));
  await expect(list()).rejects.toThrow("identity");
  expect(sdk.session).toBe(snapshot);
  service.mockResolvedValueOnce(new Response(null, { status: 401 }));
  await expect(list()).rejects.toThrow("ended");
  expect(sdk.session.status).toBe("ended");
});
it("cannot navigate or persist a late authorization transaction after disposal during discovery", async () => {
  const sdk = new ApplicationSdk(options());
  let release!: (response: Response) => void;
  const held = new Promise<Response>((resolve) => {
    release = resolve;
  });
  service.mockImplementationOnce(() => held);
  const assign = vi.fn();
  window.location.assign = assign;
  const pending = sdk.signin();
  const rejected = expect(pending).rejects.toThrow("sign-in");
  sdk.dispose();
  release(Response.json(metadata));
  await rejected;
  expect(assign).not.toHaveBeenCalled();
  expect([...values.keys()].every((key) => key.endsWith(":cleanup"))).toBe(true);
});
it.each([
  "",
  "file:///tmp/private",
  "https://user:secret@files.test/storage",
  "https://files.test/storage?token=private",
  "https://files.test/storage#fragment",
])("rejects malformed/ambiguous service configuration at the owning clients: %s", (base) => {
  expect(() => new ApplicationSdk({ ...options(), storageBaseUrl: base })).toThrow();
  expect(() => new ApplicationSdk({ ...options(), idpBaseUrl: base })).toThrow();
});
it("retires visible authentication even when persistent credential removal fails", async () => {
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const listener = vi.fn();
  sdk.subscribe(listener);
  const remove = vi.spyOn(window.localStorage, "removeItem").mockImplementation(() => {
    throw new Error("untrusted storage details");
  });
  try {
    await expect(sdk.signout()).rejects.toThrow("retry sign-out");
    expect(sdk.session.status).toBe("ended");
    expect(listener.mock.calls.at(-1)?.[0].status).toBe("ended");
  } finally {
    remove.mockRestore();
  }
});
it("keeps restore out of the callback epoch while replacing a saved login", async () => {
  const original = new ApplicationSdk(options());
  await original.handleSigninCallback(await callback(original));
  const sdk = new ApplicationSdk(options());
  const url = await callback(sdk);
  let finishOld!: (response: Response) => void;
  let finishExchange!: (response: Response) => void;
  const oldIdentity = new Promise<Response>((resolve) => {
    finishOld = resolve;
  });
  const exchange = new Promise<Response>((resolve) => {
    finishExchange = resolve;
  });
  const userinfo = vi.fn(() => oldIdentity);
  const token = vi.fn(() => exchange);
  service.mockImplementationOnce(userinfo);
  const oldRestore = sdk.restore();
  await vi.waitFor(() => expect(userinfo).toHaveBeenCalledOnce());
  service.mockImplementationOnce(token);
  const completion = sdk.handleSigninCallback(url);
  try {
    await vi.waitFor(() => expect(token).toHaveBeenCalledOnce());
    finishOld(Response.json({ sub: "alice" }));
    await oldRestore;
    await sdk.restore();
    expect(sdk.session.status).toBe("initializing");
    subject = "bob";
  } finally {
    finishOld(Response.json({ sub: "alice" }));
    finishExchange(Response.json({ access_token: "replacement", expires_in: 3600 }));
    await completion;
  }
  expect(sdk.session.identity?.subject).toBe("bob");
});
it("keeps a newer callback authenticated when an older exchange finishes late", async () => {
  const sdk = new ApplicationSdk(options());
  const first = await callback(sdk);
  const second = await callback(sdk);
  let release!: (response: Response) => void;
  const held = new Promise<Response>((resolve) => {
    release = resolve;
  });
  service.mockImplementationOnce(() => held);
  const pending = sdk.handleSigninCallback(first);
  const rejected = expect(pending).rejects.toThrow("callback");
  await vi.waitFor(() =>
    expect(service.mock.calls.some(([url]) => String(url).endsWith("/oauth2/token"))).toBe(true)
  );
  await sdk.handleSigninCallback(second);
  const snapshot = sdk.session;
  release(Response.json({ access_token: "obsolete", expires_in: 3600 }));
  await rejected;
  expect(sdk.session).toBe(snapshot);
  expect(sdk.session.status).toBe("authenticated");
  expect([...values.values()].join("")).not.toContain("obsolete");
});
it("does not let late identity establishment retire a newer successful callback", async () => {
  const sdk = new ApplicationSdk(options());
  const first = await callback(sdk);
  const second = await callback(sdk);
  let release!: (response: Response) => void;
  const held = new Promise<Response>((resolve) => {
    release = resolve;
  });
  service
    .mockResolvedValueOnce(Response.json({ access_token: "first", expires_in: 3600 }))
    .mockResolvedValueOnce(
      Response.json({
        client_id: "web",
        application: { uri: "app.test" },
      })
    )
    .mockImplementationOnce(() => held);
  const pending = sdk.handleSigninCallback(first);
  const rejected = expect(pending).rejects.toThrow("callback");
  await vi.waitFor(() =>
    expect(service.mock.calls.some(([url]) => String(url).endsWith("/userinfo"))).toBe(true)
  );
  await sdk.handleSigninCallback(second);
  const snapshot = sdk.session;
  release(Response.json({ sub: "old-user" }));
  await rejected;
  expect(sdk.session).toBe(snapshot);
  expect(sdk.session.status).toBe("authenticated");
});

it("discovers and creates through captured Storage access with explicit service prefixes and action exchange", async () => {
  const sdk = new ApplicationSdk(options());
  expect(() => sdk.storage()).toThrow("Sign in");
  await sdk.handleSigninCallback(await callback(sdk));
  const storage = sdk.storage();
  expect(await storage.listFileSystems()).toEqual([{ id: "fs-one", name: "Vault" }]);
  expect(await storage.createFileSystem("Vault")).toEqual({
    id: "created",
    name: "Vault",
  });
  const exchanges = service.mock.calls.filter(
    ([, init]) =>
      new URLSearchParams(init?.body as string).get("grant_type") ===
      "urn:ietf:params:oauth:grant-type:token-exchange"
  );
  expect(exchanges.map(([, init]) => Object.fromEntries(init?.body as URLSearchParams))).toEqual([
    expect.objectContaining({
      client_id: "web",
      subject_token: "access",
      resource: "storage:filesystems",
      authorization_details: '[{"type":"storage","actions":["read"]}]',
    }),
    expect.objectContaining({
      authorization_details: '[{"type":"storage","actions":["write"]}]',
    }),
  ]);
  await sdk.signout();
  const calls = service.mock.calls.length;
  await expect(storage.listFileSystems()).rejects.toThrow("ended");
  await expect(storage.createFileSystem("obsolete")).rejects.toThrow("ended");
  await expect(storage.openSocket("fs-one")).rejects.toThrow("ended");
  expect(service).toHaveBeenCalledTimes(calls);
});

class BrowserSocket extends EventTarget {
  static OPEN = 1;
  static instances: BrowserSocket[] = [];
  static connecting: boolean = false;
  readonly url: string;
  readyState = BrowserSocket.connecting ? 0 : 1;
  sent: unknown[] = [];
  closes = 0;
  constructor(url: string) {
    super();
    this.url = url;
    BrowserSocket.instances.push(this);
  }
  send(data: string | Uint8Array) {
    this.sent.push(typeof data === "string" ? JSON.parse(data) : data);
  }
  frame(...bytes: number[]) {
    this.dispatchEvent(new MessageEvent("message", { data: new Uint8Array(bytes).buffer }));
  }
  finish() {
    this.readyState = 3;
    this.dispatchEvent(Object.assign(new Event("close"), { wasClean: true, code: 1000 }));
  }
  close() {
    ++this.closes;
    this.readyState = 3;
    this.dispatchEvent(new Event("close"));
  }
  reply() {
    this.dispatchEvent(
      new MessageEvent("message", {
        data: '{"type":"listed","entries":[]}',
      })
    );
  }
}
function socket(index: number): BrowserSocket {
  const endpoint = BrowserSocket.instances[index];
  if (!endpoint) throw new Error(`Missing browser socket ${index}`);
  return endpoint;
}
function sockets() {
  BrowserSocket.instances = [];
  BrowserSocket.connecting = false;
  vi.stubGlobal("WebSocket", BrowserSocket);
}
const metadataReceipt = new TextEncoder().encode("00000000-0000-7000-8000-000000000001");

async function openContentCursor() {
  return { begin() {}, local_changed: () => false, acknowledge() {}, free() {} };
}

it("attaches the exact File System root, then waits for the Storage metadata receipt", async () => {
  sockets();
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const exchangeMetadata = vi.fn(async (_peer: string, frames: SyncTransport) => {
    await frames.send(Uint8Array.of(1, 9));
    expect(await frames.receive()).toEqual(Uint8Array.of(1, 8));
    // The server can close after its receipt, while the local owner's commit is pending.
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(frames.canApply()).toBe(true);
  });
  const selectContent = vi.fn(async () => ({ files: [] }));
  const fileSystem = {
    storageName: "Diary images",
    exchangeMetadata,
    selectContent,
    openContentCursor,
    onMetadataChange: () => () => {},
  } as unknown as FileSystem;
  const onSync = vi.fn();
  const attachment = sdk.attachFileSystem({ fileSystem, onSync });
  try {
    await vi.waitFor(() => expect(socket(0).sent).toEqual([Uint8Array.of(1, 9)]));
    expect(service).toHaveBeenCalledWith(
      "https://files.test/storage/filesystems/by-name",
      expect.objectContaining({
        method: "PUT",
        body: '{"name":"Diary images"}',
      })
    );
    expect(socket(0).url).toBe(
      "wss://files.test/storage/filesystems/fs-one/sync?access_token=access&mode=metadata"
    );
    const grants = service.mock.calls
      .map(([, init]) => new URLSearchParams(init?.body as string))
      .filter((body) => body.has("authorization_details"));
    expect(grants.map((body) => [body.get("resource"), body.get("authorization_details")])).toEqual(
      [
        ["storage:filesystems", '[{"type":"storage","actions":["write"]}]'],
        ["storage:filesystems", '[{"type":"storage","actions":["read","write"]}]'],
        ["storage:filesystems", '[{"type":"storage","actions":["read","write"]}]'],
      ]
    );
    socket(0).frame(1, 8);
    await vi.waitFor(() => expect(exchangeMetadata).toHaveBeenCalledOnce());
    expect(onSync).not.toHaveBeenCalled();
    expect(selectContent).not.toHaveBeenCalled();
    socket(0).frame(...metadataReceipt);
    socket(0).finish();
    await vi.waitFor(() => expect(onSync).toHaveBeenCalledOnce());
    expect(selectContent).toHaveBeenCalledOnce();
  } finally {
    await attachment.detach();
    sdk.dispose();
  }
});

it("starts a Storage round on a local File System write without a caller-supplied wake", async () => {
  sockets();
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const exchangeMetadata = vi.fn(async (_peer: string, frames: SyncTransport) => {
    await frames.send(Uint8Array.of(1, 9));
    expect(await frames.receive()).toEqual(Uint8Array.of(1, 8));
  });
  const selectContent = vi.fn(async () => ({ files: [] }));
  let notify: (() => void) | undefined;
  const fileSystem = {
    storageName: "Diary images",
    exchangeMetadata,
    selectContent,
    openContentCursor,
    onMetadataChange(listener: () => void) {
      notify = listener;
      return () => {
        notify = undefined;
      };
    },
  } as unknown as FileSystem;
  const onSync = vi.fn();
  const attachment = sdk.attachFileSystem({ fileSystem, onSync });
  try {
    await vi.waitFor(() => expect(socket(0).sent).toEqual([Uint8Array.of(1, 9)]));
    socket(0).frame(1, 8);
    await vi.waitFor(() => expect(exchangeMetadata).toHaveBeenCalledOnce());
    socket(0).frame(...metadataReceipt);
    socket(0).finish();
    await vi.waitFor(() => expect(onSync).toHaveBeenCalledOnce());
    expect(selectContent).toHaveBeenCalledOnce();
    notify?.();
    await vi.waitFor(() => expect(exchangeMetadata).toHaveBeenCalledTimes(2));
    expect(socket(1).sent).toEqual([Uint8Array.of(1, 9)]);
    expect(new URL(socket(1).url).searchParams.get("checkpoint")).toBe(
      new TextDecoder().decode(metadataReceipt)
    );
  } finally {
    await attachment.detach();
    sdk.dispose();
  }
});

it("uploads or restores every file using the existing binary sessions and durable receipts", async () => {
  sockets();
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const file = (path: string, hasContent = true) => ({
    path,
    revision: `revision:${path}`,
    hasContent,
  });
  const serveFile = vi.fn(async (_path: string, _peer: string, frames: SyncTransport) => {
    expect(await frames.receive()).toEqual(Uint8Array.of(0, 42));
    await frames.send(Uint8Array.of(7));
  });
  let commitDownload: (() => void) | undefined;
  const fetchFileFrom = vi.fn(async (_path: string, _peer: string, frames: SyncTransport) => {
    await frames.send(Uint8Array.of(0, 8));
    expect(await frames.receive()).toEqual(Uint8Array.of(8));
    await new Promise<void>((resolve) => {
      commitDownload = resolve;
    });
  });
  const fileSystem = {
    storageName: "Diary images",
    exchangeMetadata: async () => {},
    openContentCursor,
    selectContent: async () => ({
      files: [
        file("/already.png"),
        file("/nested/upload.png"),
        file("/nested/café & #.png", false),
      ],
    }),
    serveFile,
    fetchFileFrom,
    onMetadataChange: () => () => {},
  } as unknown as FileSystem;
  const onStatus = vi.fn();
  const onSync = vi.fn();
  const attachment = sdk.attachFileSystem({ fileSystem, onStatus, onSync });
  async function endpoint(index: number, mode: string, path?: string) {
    await vi.waitFor(() => expect(BrowserSocket.instances.length).toBeGreaterThan(index));
    const socketUrl = new URL(socket(index).url);
    expect(socketUrl.searchParams.get("mode")).toBe(mode);
    expect(socketUrl.searchParams.get("path")).toBe(path ?? null);
    return socket(index);
  }
  try {
    (await endpoint(0, "metadata")).frame(...metadataReceipt);
    (await endpoint(1, "upload", "/already.png")).frame(0);
    const upload = await endpoint(2, "upload", "/nested/upload.png");
    upload.frame(0, 42);
    await vi.waitFor(() => expect(upload.sent).toEqual([Uint8Array.of(7)]));
    expect(serveFile).toHaveBeenCalledExactlyOnceWith(
      "/nested/upload.png",
      expect.any(String),
      expect.any(Object)
    );
    expect(BrowserSocket.instances).toHaveLength(3);
    upload.frame(0);
    const download = await endpoint(3, "download", "/nested/café & #.png");
    download.frame(8);
    await vi.waitFor(() => expect(commitDownload).toBeDefined());
    expect(download.sent).toEqual([Uint8Array.of(0, 8)]);
    expect(onSync).not.toHaveBeenCalled();
    commitDownload?.();
    await vi.waitFor(() => expect(onSync).toHaveBeenCalledOnce());
    expect(download.sent).toEqual([Uint8Array.of(0, 8), Uint8Array.of(0)]);
    expect(onStatus).toHaveBeenLastCalledWith({ status: "synced" });
  } finally {
    commitDownload?.();
    await attachment.detach();
    sdk.dispose();
  }
});

it.each(["detach", "replacement", "sign-out"])(
  "retires File System work on %s without closing local data",
  async (end) => {
    sockets();
    const sdk = new ApplicationSdk(options());
    const exchangeMetadata = vi.fn(async (_peer: string, frames: SyncTransport) => {
      await frames.receive();
    });
    const close = vi.fn();
    const selectContent = vi.fn();
    let notify: (() => void) | undefined;
    const fileSystem = {
      storageName: "Diary images",
      exchangeMetadata,
      close,
      selectContent,
      openContentCursor,
      onMetadataChange(listener: () => void) {
        notify = listener;
        return () => {
          notify = undefined;
        };
      },
    } as unknown as FileSystem;
    const onStatus = vi.fn();
    const onSync = vi.fn();
    expect(() => sdk.attachFileSystem({ fileSystem })).toThrow("Sign in");
    await sdk.handleSigninCallback(await callback(sdk));
    const attachment = sdk.attachFileSystem({ fileSystem, onStatus, onSync });
    try {
      await vi.waitFor(() => expect(exchangeMetadata).toHaveBeenCalledOnce());
      notify?.();
      if (end === "replacement") await sdk.handleSigninCallback(await callback(sdk));
      if (end === "sign-out") await sdk.signout();
      if (end !== "detach") expect(socket(0).closes).toBe(1);
      await attachment.detach();
      await attachment.detach();
      window.dispatchEvent(new Event("focus"));
      notify?.();
      await Promise.resolve();
      expect(socket(0).closes).toBe(1);
      expect(BrowserSocket.instances).toHaveLength(1);
      expect(onStatus.mock.calls).toEqual([[{ status: "connecting" }], [{ status: "syncing" }]]);
      expect(onSync).not.toHaveBeenCalled();
      expect(selectContent).not.toHaveBeenCalled();
      expect(close).not.toHaveBeenCalled();
    } finally {
      await attachment.detach();
      sdk.dispose();
    }
  }
);

it("reports a failed round and retries on browser and local-change wakeups", async () => {
  sockets();
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  let notify: (() => void) | undefined;
  const fileSystem = {
    storageName: "Diary images",
    exchangeMetadata: async () => {},
    openContentCursor,
    selectContent: async () => ({ files: [] }),
    onMetadataChange(listener: () => void) {
      notify = listener;
      return () => {
        notify = undefined;
      };
    },
  } as unknown as FileSystem;
  const onStatus = vi.fn();
  const onSync = vi.fn();
  const attachment = sdk.attachFileSystem({ fileSystem, onStatus, onSync });
  try {
    await vi.waitFor(() => expect(BrowserSocket.instances).toHaveLength(1));
    socket(0).frame(1);
    await vi.waitFor(() => expect(onSync).toHaveBeenCalledOnce());
    expect(onStatus).toHaveBeenLastCalledWith({
      status: "error",
      error: expect.any(Error),
    });
    expect(socket(0).closes).toBe(1);
    for (const [index, wake] of ["online", "focus", "pageshow", "local-change"].entries()) {
      if (wake === "local-change") notify?.();
      else {
        fileWatermark++;
        window.dispatchEvent(new Event(wake));
      }
      await vi.waitFor(() => expect(BrowserSocket.instances).toHaveLength(index + 2));
      socket(index + 1).frame(...metadataReceipt);
      await vi.waitFor(() => expect(onSync).toHaveBeenCalledTimes(index + 2));
      expect(onStatus).toHaveBeenLastCalledWith({ status: "synced" });
    }
  } finally {
    await attachment.detach();
    sdk.dispose();
  }
});

it("isolates lifecycle event target, currentTarget and listener receiver from the raw credential-bearing transport", async () => {
  sockets();
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const connection = await sdk.storage().openSocket("fs-one");
  const endpoint = socket(0);
  const observed: unknown[] = [];
  const listener = function (this: unknown, event: Event) {
    observed.push(this, event.target, event.currentTarget);
    expect(event.composedPath()).not.toContain(endpoint);
    expect("data" in event).toBe(false);
    expect("error" in event).toBe(false);
  };
  const removed = vi.fn();
  connection.socket.addEventListener("error", removed);
  connection.socket.removeEventListener("error", removed);
  connection.socket.addEventListener("error", listener, { once: true });
  endpoint.dispatchEvent(Object.assign(new Event("error"), { error: endpoint }));
  endpoint.dispatchEvent(new Event("error"));
  expect(observed).toHaveLength(3);
  expect(removed).not.toHaveBeenCalled();
  connection.socket.addEventListener("close", listener);
  await sdk.signout();
  connection.close();
  expect(observed).toHaveLength(6);
  for (const value of observed) {
    expect(value).not.toBe(endpoint);
    expect(value).not.toHaveProperty("send");
    expect(value).not.toHaveProperty("url");
  }
  endpoint.dispatchEvent(new Event("error"));
  expect(observed).toHaveLength(6);
  await expect(connection.request({ type: "list", path: "" })).rejects.toThrow("ended");
  expect(endpoint.sent).toHaveLength(0);
});
it("guards adopted requests and queued work after retirement; only the recipient closes an adopted connection, once", async () => {
  sockets();
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const connection = await sdk.storage().openSocket("fs-one");
  const endpoint = socket(0);
  expect("send" in connection.socket).toBe(false);
  expect(endpoint.url).toBe("wss://files.test/storage?access_token=access&filesystem_id=fs-one");
  const exchange = [...service.mock.calls]
    .reverse()
    .find(
      ([, init]) =>
        new URLSearchParams(init?.body as string).get("grant_type") ===
        "urn:ietf:params:oauth:grant-type:token-exchange"
    );
  expect(new URLSearchParams(exchange?.[1]?.body as string).get("authorization_details")).toBe(
    '[{"type":"storage","actions":["read","write"]}]'
  );
  const first = connection.request({ type: "list", path: "" });
  const second = connection.request({ type: "list", path: "secrets" });
  const rejectedFirst = expect(first).rejects.toThrow("ended");
  const rejectedSecond = expect(second).rejects.toThrow("ended");
  await vi.waitFor(() => expect(endpoint.sent).toHaveLength(1));
  await sdk.signout();
  sdk.dispose();
  expect(endpoint.closes).toBe(0);
  endpoint.reply();
  await rejectedFirst;
  await rejectedSecond;
  await expect(connection.request({ type: "list", path: "" })).rejects.toThrow("ended");
  expect(endpoint.sent).toHaveLength(1);
  connection.close();
  connection.close();
  expect(endpoint.closes).toBe(1);
});
it("closes an obsolete successful open before handoff", async () => {
  sockets();
  BrowserSocket.connecting = true;
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const pending = sdk.storage().openSocket("fs-one");
  const rejected = expect(pending).rejects.toThrow("ended");
  await vi.waitFor(() => expect(BrowserSocket.instances).toHaveLength(1));
  const endpoint = socket(0);
  endpoint.readyState = 1;
  endpoint.dispatchEvent(new Event("open"));
  sdk.dispose();
  await rejected;
  expect(endpoint.closes).toBe(1);
  expect(endpoint.sent).toHaveLength(0);
});

it("disposal cancels an untransferred opening socket even when the server never opens", async () => {
  sockets();
  BrowserSocket.connecting = true;
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const pending = sdk.storage().openSocket("fs-one");
  const rejected = expect(pending).rejects.toThrow();
  await vi.waitFor(() => expect(BrowserSocket.instances).toHaveLength(1));
  sdk.dispose();
  await vi.waitFor(() => expect(socket(0).closes).toBe(1));
  await rejected;
});

it.each(["list", "create"])(
  "rejects an obsolete %s completion without affecting a replacement context",
  async (operation) => {
    const controlled = vi.fn(service.getMockImplementation());
    const sdk = new ApplicationSdk({ ...options(), fetch: controlled });
    await sdk.handleSigninCallback(await callback(sdk));
    const access = sdk.storage();
    let release!: (response: Response) => void;
    const held = new Promise<Response>((resolve) => {
      release = resolve;
    });
    controlled.mockImplementation((url, init) =>
      String(url).endsWith("/storage/filesystems") ? held : service(url, init)
    );
    const pending =
      operation === "list" ? access.listFileSystems() : access.createFileSystem("Vault");
    const rejected = expect(pending).rejects.toThrow("ended");
    await vi.waitFor(() =>
      expect(
        controlled.mock.calls.some(([url]) => String(url).endsWith("/storage/filesystems"))
      ).toBe(true)
    );
    sdk.dispose();
    const next = new ApplicationSdk(options());
    await next.handleSigninCallback(await callback(next));
    const snapshot = next.session;
    release(
      Response.json(
        operation === "list" ? [{ id: "obsolete", name: "Old" }] : { id: "obsolete", name: "Old" }
      )
    );
    await rejected;
    expect(next.session).toBe(snapshot);
    expect(await next.storage().listFileSystems()).toEqual([{ id: "fs-one", name: "Vault" }]);
  }
);
it.each([401, 403, "offline"])(
  "does not end authentication on Storage denial/transient failure: %s",
  async (failure) => {
    const implementation = service.getMockImplementation();
    if (!implementation) throw new Error("Missing service implementation");
    const controlled = vi.fn(implementation);
    const sdk = new ApplicationSdk({ ...options(), fetch: controlled });
    await sdk.handleSigninCallback(await callback(sdk));
    const snapshot = sdk.session;
    const access = sdk.storage();
    controlled.mockImplementation((url, init) => {
      if (!String(url).endsWith("/storage/filesystems")) return service(url, init);
      if (failure === "offline") throw new Error("Network unavailable");
      return Promise.resolve(new Response(null, { status: Number(failure) }));
    });
    await expect(access.listFileSystems()).rejects.toThrow(
      failure === "offline" ? "request failed" : `Filesystem list failed: ${failure}`
    );
    expect(sdk.session).toBe(snapshot);
    controlled.mockImplementation(implementation);
    await expect(access.listFileSystems()).resolves.toEqual([{ id: "fs-one", name: "Vault" }]);
  }
);
it("uses the scoped KV catalog and rejects a response completed after caller cancellation", async () => {
  const catalog = [{ id: "kv-one", name: "Settings" }];
  const fetchKv = vi.fn(async () => Response.json(catalog));
  const sdk = new ApplicationSdk({
    ...options(),
    fetch: (url, init) => (String(url).endsWith("/storage/kv") ? fetchKv() : service(url, init)),
  });
  await sdk.handleSigninCallback(await callback(sdk));
  const storage = sdk.storage();
  expect(storage).not.toHaveProperty("getStorageToken");
  expect(storage).not.toHaveProperty("openFileSystemSync");
  await expect(storage.listKvStores()).resolves.toEqual(catalog);
  let release!: (response: Response) => void;
  fetchKv.mockReturnValueOnce(
    new Promise<Response>((resolve) => {
      release = resolve;
    })
  );
  const controller = new AbortController();
  const pending = storage.listKvStores(controller.signal);
  const rejected = expect(pending).rejects.toThrow("Catalog cancelled");
  await vi.waitFor(() => expect(fetchKv).toHaveBeenCalledTimes(2));
  controller.abort(new Error("Catalog cancelled"));
  release(Response.json(catalog));
  await rejected;
});

it("caller cancellation closes a failed open, and closing an adopted handle rejects new requests without transport work", async () => {
  sockets();
  BrowserSocket.connecting = true;
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const access = sdk.storage();
  const controller = new AbortController();
  const pending = access.openSocket("fs-one", controller.signal);
  const rejected = expect(pending).rejects.toThrow("cancelled");
  await vi.waitFor(() => expect(BrowserSocket.instances).toHaveLength(1));
  controller.abort();
  await rejected;
  expect(socket(0).closes).toBe(1);
  BrowserSocket.connecting = false;
  const adopted = await access.openSocket("fs-one");
  adopted.close();
  adopted.close();
  await expect(adopted.request({ type: "list", path: "" })).rejects.toThrow("closed");
  expect(socket(1).closes).toBe(1);
  expect(socket(1).sent).toEqual([]);
});

it("rejects newly requested work immediately after retirement even behind an outstanding request", async () => {
  sockets();
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const connection = await sdk.storage().openSocket("fs-one");
  const pending = connection.request({ type: "list", path: "" });
  const rejected = expect(pending).rejects.toThrow("ended");
  await vi.waitFor(() => expect(socket(0).sent).toHaveLength(1));
  await sdk.signout();
  let denied = false;
  const next = connection.request({ type: "list", path: "secrets" }).catch(() => {
    denied = true;
  });
  try {
    await vi.waitFor(() => expect(denied).toBe(true));
  } finally {
    connection.close();
    await rejected;
    await next;
  }
  expect(socket(0).sent).toHaveLength(1);
});

it.each(["list", "create", "open", "ensure", "sql"])(
  "cannot send obsolete %s work held in token exchange into a replacement context",
  async (operation) => {
    sockets();
    const controlled = vi.fn(service.getMockImplementation());
    const sdk = new ApplicationSdk({ ...options(), fetch: controlled });
    await sdk.handleSigninCallback(await callback(sdk));
    const access = sdk.storage();
    let release!: (response: Response) => void;
    let exchanging = false;
    const held = new Promise<Response>((resolve) => {
      release = resolve;
    });
    controlled.mockImplementation((url, init) => {
      if (
        new URLSearchParams(init?.body as string).get("grant_type") ===
        "urn:ietf:params:oauth:grant-type:token-exchange"
      ) {
        exchanging = true;
        return held;
      }
      return service(url, init);
    });
    const pending =
      operation === "list"
        ? access.listFileSystems()
        : operation === "create"
          ? access.createFileSystem("Vault")
          : operation === "ensure"
            ? access.ensureDatabase({ creationKey: "chosen" })
            : operation === "sql"
              ? access.executeSql(
                  "db",
                  {
                    statements: [{ sql: "DELETE FROM records", params: [] }],
                  },
                  ["write"]
                )
              : access.openSocket("fs-one");
    const rejected = expect(pending).rejects.toThrow("ended");
    await vi.waitFor(() => expect(exchanging).toBe(true));
    sdk.dispose();
    const next = new ApplicationSdk(options());
    await next.handleSigninCallback(await callback(next));
    const snapshot = next.session;
    const requests = controlled.mock.calls.length;
    release(Response.json({ access_token: "obsolete-storage-token" }));
    await rejected;
    expect(controlled).toHaveBeenCalledTimes(requests);
    expect(BrowserSocket.instances).toHaveLength(0);
    expect(next.session).toBe(snapshot);
  }
);
it("replaces callback generations without letting retained Storage access follow the new User", async () => {
  sockets();
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const old = sdk.storage();
  const connection = await old.openSocket("fs-one");
  const next = await callback(sdk);
  subject = "bob";
  await sdk.handleSigninCallback(next);
  const calls = service.mock.calls.length;
  await expect(old.listFileSystems()).rejects.toThrow("ended");
  await expect(connection.request({ type: "list", path: "" })).rejects.toThrow("ended");
  expect(service).toHaveBeenCalledTimes(calls);
  expect(sdk.session.identity?.subject).toBe("bob");
  connection.close();
  await expect(sdk.storage().listFileSystems()).resolves.toEqual([{ id: "fs-one", name: "Vault" }]);
});

it("SQL capability is explicit, sends no provisioning on restore, and suppresses retired completions", async () => {
  const controlled = vi.fn(service.getMockImplementation());
  const sdk = new ApplicationSdk({ ...options(), fetch: controlled });
  await sdk.handleSigninCallback(await callback(sdk));
  const restored = new ApplicationSdk({ ...options(), fetch: controlled });
  await restored.restore();
  restored.storage();
  const storage = sdk.storage();
  expect(controlled.mock.calls.every(([url]) => !String(url).includes("/databases"))).toBe(true);
  let release!: (response: Response) => void;
  const held = new Promise<Response>((resolve) => {
    release = resolve;
  });
  controlled.mockImplementation((url, init) =>
    String(url).endsWith("/databases/ensure") ? held : service(url, init)
  );
  const pending = storage.ensureDatabase({
    creationKey: "application-owned-key",
  });
  const rejected = expect(pending).rejects.toThrow("ended");
  await vi.waitFor(() =>
    expect(controlled.mock.calls.some(([url]) => String(url).endsWith("/databases/ensure"))).toBe(
      true
    )
  );
  sdk.dispose();
  release(Response.json({ id: "old", name: null }));
  await rejected;
  const sent = controlled.mock.calls.length;
  await expect(
    storage.executeSql("old", { statements: [{ sql: "DELETE FROM records", params: [] }] }, [
      "write",
    ])
  ).rejects.toThrow("ended");
  expect(controlled.mock.calls).toHaveLength(sent);
  restored.dispose();
});

it("same-identity SQL renewal keeps capabilities and database denial does not end IdP authentication", async () => {
  const controlled = vi.fn(service.getMockImplementation());
  const sdk = new ApplicationSdk({ ...options(), fetch: controlled });
  await sdk.handleSigninCallback(await callback(sdk));
  const storage = sdk.storage();
  const snapshot = sdk.session;
  let denied = false;
  controlled.mockImplementation((url, init) =>
    String(url).endsWith("/databases/db/sql")
      ? Promise.resolve(
          denied
            ? Response.json({ code: "forbidden" }, { status: 403 })
            : Response.json({ results: [{ columns: [], rows: [] }] })
        )
      : service(url, init)
  );
  const clock = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 3600000);
  try {
    await expect(
      storage.executeSql("db", { statements: [{ sql: "SELECT id FROM records", params: [] }] }, [
        "read",
      ])
    ).resolves.toMatchObject({ results: [{ rows: [] }] });
    expect(sdk.session).toBe(snapshot);
    denied = true;
    await expect(
      storage.executeSql("db", { statements: [{ sql: "SELECT id FROM records", params: [] }] }, [
        "read",
      ])
    ).rejects.toThrow("403");
    expect(sdk.session).toBe(snapshot);
  } finally {
    clock.mockRestore();
    sdk.dispose();
  }
});

it("retires old Storage access on replacement by the same User in another tab", async () => {
  const first = new ApplicationSdk(options());
  await first.handleSigninCallback(await callback(first));
  const access = first.storage();
  const other = new ApplicationSdk(options());
  await other.handleSigninCallback(await callback(other));
  const calls = service.mock.calls.length;
  await expect(access.listFileSystems()).rejects.toThrow("ended");
  expect(service).toHaveBeenCalledTimes(calls);
  const reload = new ApplicationSdk(options());
  await reload.restore();
  expect(reload.session.status).toBe("authenticated");
});

it("blocks restore after failed cleanup and allows sign-out to be retried after reload", async () => {
  const first = new ApplicationSdk(options());
  await first.handleSigninCallback(await callback(first));
  const remove = vi.spyOn(window.localStorage, "removeItem").mockImplementation(() => {
    throw new Error("blocked");
  });
  try {
    await expect(first.signout()).rejects.toThrow();
    const reload = new ApplicationSdk(options());
    await expect(reload.restore()).rejects.toThrow(/sign-out/i);
    expect(reload.session.status).toBe("ended");
    expect(() => reload.storage()).toThrow();
    remove.mockRestore();
    await reload.signout();
    const next = new ApplicationSdk(options());
    await next.restore();
    expect(next.session.status).toBe("unauthenticated");
  } finally {
    remove.mockRestore();
  }
});

it.each(["explicit ID", "creation key", "token failure"] as const)(
  "attaches named SQL by %s and reports sanitized failures",
  async (mode) => {
    const resourceId = "12345678-1234-1234-1234-123456789abc";
    const details = "private server details";
    const lookup = vi.fn(() => new Response(null, { status: 404 }));
    const catalog = vi.fn(() => Response.json({ id: resourceId, name: "vault" }));
    const sent = vi.fn<(frame: Uint8Array) => void>();
    class DeniedSocket extends EventTarget {
      constructor() {
        super();
        queueMicrotask(() => this.dispatchEvent(new Event("open")));
      }
      send(frame: Uint8Array) {
        sent(frame);
        if (sent.mock.calls.length === 1) {
          // Storage echoes the Hello before it accepts a revisioned pull.
          const data = Uint8Array.from(frame).buffer;
          queueMicrotask(() => this.dispatchEvent(new MessageEvent("message", { data })));
        }
        if (sent.mock.calls.length === 2) {
          // Storage sync protocol v1: Abort(Unauthorized).
          const data = Uint8Array.from(Buffer.from("0100020000000400fbd7b525", "hex")).buffer;
          queueMicrotask(() => this.dispatchEvent(new MessageEvent("message", { data })));
        }
      }
      close() {}
    }
    vi.stubGlobal("WebSocket", DeniedSocket);
    const onSyncStatus = vi.fn();
    const sdk = new ApplicationSdk({
      ...options(),
      onSyncStatus,
      async fetch(input, init) {
        const url = new URL(String(input));
        if (url.pathname.endsWith("/databases/by-creation-key")) {
          expect(url.searchParams.get("creation_key")).toBe("vault");
          return lookup();
        }
        if (url.pathname.endsWith("/databases/ensure")) {
          expect(JSON.parse(String(init?.body))).toEqual({ creationKey: "vault", name: "vault" });
          return catalog();
        }
        if (new URLSearchParams(init?.body as string).has("resource")) {
          return mode === "token failure"
            ? Response.json({ error_description: details }, { status: 403 })
            : Response.json({ access_token: "storage-token" });
        }
        return service(input, init);
      },
    });
    await sdk.handleSigninCallback(await callback(sdk));
    const syncReplica: Database["syncReplica"] = async (peer) => {
      const id = await peer.locate(false);
      expect(id).toBe(mode === "creation key" ? undefined : resourceId);
      const destination = await peer.locate(true);
      if (!destination) throw new Error("Expected a SQL sync destination");
      await peer.open(destination, "pull", undefined, undefined);
      throw new Error("Expected Storage to deny access");
    };
    const database = {
      storageName: "vault",
      onLocalCommit: () => () => {},
      syncReplica,
    } as unknown as Database;
    const attachment = sdk.attachSqlDatabase({
      database,
      ...(mode === "creation key" ? {} : { resourceId }),
    });
    try {
      await vi.waitFor(() =>
        expect(onSyncStatus).toHaveBeenLastCalledWith({
          databaseName: "vault",
          status: "error",
          error: expect.objectContaining({
            message:
              mode === "token failure"
                ? "Storage token exchange failed: 403"
                : "Sync authorization rejected",
          }),
        })
      );
      expect(lookup).toHaveBeenCalledTimes(mode === "creation key" ? 2 : 0);
      expect(catalog).toHaveBeenCalledTimes(mode === "creation key" ? 1 : 0);
      if (mode === "token failure") {
        expect(sent).not.toHaveBeenCalled();
      } else {
        const attach = sent.mock.calls[1]?.[0];
        expect(Buffer.from(attach ?? []).toString("hex")).toContain(resourceId.replaceAll("-", ""));
      }
      expect(sdk.session.status).toBe("authenticated");
    } finally {
      await attachment.detach();
      sdk.dispose();
    }
  }
);

it.each([new Error("startup failed"), { reason: "startup failed" }])(
  "reports SQL startup failures with the database name: %s",
  async (cause) => {
    const onSyncStatus = vi.fn();
    const sdk = new ApplicationSdk({ ...options(), onSyncStatus });
    await sdk.handleSigninCallback(await callback(sdk));
    const database = {
      storageName: "vault",
      onLocalCommit() {
        throw cause;
      },
    } as unknown as Database;
    const attachment = sdk.attachSqlDatabase({ database });
    await vi.waitFor(() => expect(onSyncStatus).toHaveBeenCalledOnce());
    const reported = onSyncStatus.mock.calls[0]?.[0];
    expect(reported).toMatchObject({ status: "error", databaseName: "vault" });
    expect(cause instanceof Error ? reported.error : reported.error.cause).toBe(cause);
    await attachment.detach();
  }
);

it("reports the actual SQL exchange error and suppresses late status after login replacement", async () => {
  const onSyncStatus = vi.fn();
  const unsubscribe = vi.fn();
  const close = vi.fn();
  const cause = new Error("exchange failed");
  let wake: (() => void) | undefined;
  let rejectLate: ((cause: Error) => void) | undefined;
  const syncReplica = vi
    .fn<Database["syncReplica"]>()
    .mockRejectedValueOnce(cause)
    .mockImplementationOnce(
      () =>
        new Promise((_resolve, reject) => {
          rejectLate = reject;
        })
    );
  const database = {
    storageName: "vault",
    onLocalCommit(callback: () => void) {
      wake = callback;
      return unsubscribe;
    },
    syncReplica,
    close,
  } as unknown as Database;
  const sdk = new ApplicationSdk({ ...options(), onSyncStatus });
  await sdk.handleSigninCallback(await callback(sdk));
  const attachment = sdk.attachSqlDatabase({ database });
  await vi.waitFor(() =>
    expect(onSyncStatus).toHaveBeenCalledWith({
      status: "error",
      databaseName: "vault",
      error: cause,
    })
  );
  expect(onSyncStatus.mock.calls.find(([status]) => status.status === "error")?.[0].error).toBe(
    cause
  );
  void wake?.();
  await vi.waitFor(() => expect(rejectLate).toBeDefined());
  const replacement = new ApplicationSdk(options());
  await replacement.handleSigninCallback(await callback(replacement));
  dispatchStoredTokenChange();
  expect(syncReplica.mock.calls[1]?.[0].active()).toBe(false);
  rejectLate?.(new Error("late after replacement"));
  await Promise.all([attachment.detach(), attachment.detach()]);
  expect(onSyncStatus.mock.calls.filter(([status]) => status.status === "error")).toHaveLength(1);
  expect(unsubscribe).toHaveBeenCalledOnce();
  expect(close).not.toHaveBeenCalled();
  expect(replacement.session.status).toBe("authenticated");
});

it("rejects an in-memory Database for named SQL attachment", async () => {
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const database = { storageName: undefined } as unknown as Database;
  expect(() => sdk.attachSqlDatabase({ database })).toThrow("Attach a persistent SQL database");
});

it("does not persist a callback that was in flight when another tab signed out", async () => {
  const sdk = new ApplicationSdk(options());
  const url = await callback(sdk);
  let release!: (response: Response) => void;
  const held = new Promise<Response>((resolve) => {
    release = resolve;
  });
  service.mockImplementationOnce(() => held);
  const pending = sdk.handleSigninCallback(url);
  const rejected = expect(pending).rejects.toThrow("callback");
  await vi.waitFor(() =>
    expect(service.mock.calls.some(([url]) => String(url).endsWith("/oauth2/token"))).toBe(true)
  );
  await new ApplicationSdk(options()).signout();
  release(Response.json({ access_token: "late", expires_in: 3600 }));
  await rejected;
  const reload = new ApplicationSdk(options());
  await reload.restore();
  expect(reload.session.status).toBe("unauthenticated");
});

function dispatchStoredTokenChange() {
  const key = [...values.keys()].find((key) => key.endsWith(":response")) ?? null;
  window.dispatchEvent(
    Object.assign(new Event("storage"), {
      key,
      storageArea: window.localStorage,
    })
  );
}

it("keeps the login when another tab wins an overlapping token renewal", async () => {
  const first = new ApplicationSdk(options());
  await first.handleSigninCallback(await callback(first));
  const other = new ApplicationSdk(options());
  await other.restore();
  const snapshot = first.session;
  const date = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 3600000);
  let release!: (response: Response) => void;
  const held = new Promise<Response>((resolve) => {
    release = resolve;
  });
  service.mockImplementationOnce(() => held);
  try {
    const pending = first.storage().listFileSystems();
    const result = expect(pending).resolves.toEqual([{ id: "fs-one", name: "Vault" }]);
    await vi.waitFor(() => expect(service.mock.results.at(-1)?.value).toBe(held));
    await other.storage().listFileSystems();
    dispatchStoredTokenChange();
    release(new Response(null, { status: 401 }));
    await result;
    expect(first.session).toBe(snapshot);
  } finally {
    date.mockRestore();
  }
});

it("populates Session.userName and trimmed userEmail from userinfo", async () => {
  const sdk = new ApplicationSdk({
    ...options(),
    fetch: (input, init) =>
      String(input).endsWith("/userinfo")
        ? Promise.resolve(
            Response.json({
              sub: "alice",
              preferred_username: "  alice.smith  ",
              name: "Alice Smith",
              email: "  alice@example.com  ",
            })
          )
        : service(input, init),
  });
  await sdk.handleSigninCallback(await callback(sdk));
  expect(sdk.session.userName).toBe("alice.smith");
  expect(sdk.session.userEmail).toBe("alice@example.com");

  const fallback = new ApplicationSdk({
    ...options("fallback"),
    fetch: (input, init) =>
      String(input).endsWith("/userinfo")
        ? Promise.resolve(
            Response.json({
              sub: "bob",
              preferred_username: "   ",
              name: "  Bob Jones  ",
              email: "   ",
            })
          )
        : service(input, init),
  });
  await fallback.handleSigninCallback(await callback(fallback));
  expect(fallback.session.userName).toBe("Bob Jones");
  expect(fallback.session.userEmail).toBeUndefined();
});

it("uses explicit creationKey for SQL sync while reporting local databaseName", async () => {
  const resourceId = "12345678-1234-1234-1234-123456789abc";
  const onSyncStatus = vi.fn();
  const lookup = vi.fn(() => new Response(null, { status: 404 }));
  const ensure = vi.fn(() => Response.json({ id: resourceId, name: "logger" }));
  const sdk = new ApplicationSdk({
    ...options(),
    onSyncStatus,
    async fetch(input, init) {
      const url = new URL(String(input));
      if (url.pathname.endsWith("/databases/by-creation-key")) {
        expect(url.searchParams.get("creation_key")).toBe("logger");
        return lookup();
      }
      if (url.pathname.endsWith("/databases/ensure")) {
        expect(JSON.parse(String(init?.body))).toEqual({ creationKey: "logger", name: "logger" });
        return ensure();
      }
      return service(input, init);
    },
  });
  await sdk.handleSigninCallback(await callback(sdk));
  expect(sdk.storageBaseUrl).toBe("https://files.test/storage");
  const database = {
    storageName: "logger-local-account",
    onLocalCommit: () => () => {},
    syncReplica: async (peer: Parameters<Database["syncReplica"]>[0]) => {
      expect(await peer.locate(false)).toBeUndefined();
      expect(await peer.locate(true)).toBe(resourceId);
      return resourceId;
    },
  } as unknown as Database;
  const attachment = sdk.attachSqlDatabase({ database, creationKey: "logger" });
  try {
    await vi.waitFor(() =>
      expect(onSyncStatus).toHaveBeenLastCalledWith({
        databaseName: "logger-local-account",
        status: "synced",
      })
    );
    expect(lookup).toHaveBeenCalledTimes(2);
    expect(ensure).toHaveBeenCalledOnce();
    expect(() => sdk.attachSqlDatabase({ database, resourceId, creationKey: "logger" })).toThrow(
      "resourceId"
    );
    expect(() => sdk.attachSqlDatabase({ database, creationKey: "   " })).toThrow();
    expect(() => sdk.attachSqlDatabase({ database, creationKey: " logger " })).toThrow();
    expect(() =>
      sdk.attachSqlDatabase({ database, creationKey: 123 as unknown as string })
    ).toThrow();
    expect(() => sdk.attachSqlDatabase({ database, creationKey: "a".repeat(129) })).toThrow();
    expect(() => sdk.attachSqlDatabase({ database, creationKey: "é".repeat(65) })).toThrow();
    expect(() =>
      sdk.attachFileSystem({
        fileSystem: { storageName: "logger-attachments-local" } as unknown as FileSystem,
        name: "   ",
      })
    ).toThrow();
    expect(() =>
      sdk.attachFileSystem({
        fileSystem: { storageName: "logger-attachments-local" } as unknown as FileSystem,
        name: " logger-attachments ",
      })
    ).toThrow();
    expect(() =>
      sdk.attachFileSystem({
        fileSystem: { storageName: "logger-attachments-local" } as unknown as FileSystem,
        name: 123 as unknown as string,
      })
    ).toThrow();
  } finally {
    await attachment.detach();
    sdk.dispose();
  }
});

it("binds a remembered SQL destination to the requested Resource", async () => {
  const sdk = new ApplicationSdk(options());
  await sdk.handleSigninCallback(await callback(sdk));
  const scopes: string[] = [];
  const database = {
    storageName: "vault",
    onLocalCommit: () => () => {},
    syncReplica: async (_peer: unknown, { scope }: { scope: string }) => {
      scopes.push(scope);
      return undefined;
    },
  } as unknown as Database;
  try {
    for (const resourceId of [
      "11111111-1111-4111-8111-111111111111",
      "22222222-2222-4222-8222-222222222222",
    ]) {
      const attachment = sdk.attachSqlDatabase({ database, resourceId });
      await vi.waitFor(() => expect(scopes.at(-1)).toContain(resourceId));
      await attachment.detach();
    }
    expect(new Set(scopes).size).toBe(2);
  } finally {
    sdk.dispose();
  }
});
