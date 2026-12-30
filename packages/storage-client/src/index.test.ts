import { afterEach, describe, expect, it, vi } from "vitest";

import { fileSystemFrames } from "./file-system-frames";
import * as storageClientApi from "./index";
import { StorageClient } from "./index";

afterEach(() => vi.unstubAllGlobals());

class TestSocket extends EventTarget {
  static OPEN = 1;
  static last: TestSocket;
  readyState = 1;
  readonly url: string;
  constructor(url: string) {
    super();
    this.url = url;
    TestSocket.last = this;
  }
  send = vi.fn((message: string) => {
    const request = JSON.parse(message);
    const response =
      request.type === "read"
        ? { type: "read", content: [42] }
        : request.type === "write"
          ? {
              type: "written",
              entry: {
                name: "secret.json",
                hash: "hash",
                size: 1,
                local: true,
              },
            }
          : { type: "error", code: "invalidRequest" };
    queueMicrotask(() =>
      this.dispatchEvent(new MessageEvent("message", { data: JSON.stringify(response) }))
    );
  });
  close = vi.fn();
}

it("reports the Storage upload integrity error while waiting for a receipt", async () => {
  const socket = new TestSocket("wss://storage.example/storage");
  const frames = fileSystemFrames(socket as unknown as WebSocket, new AbortController().signal);
  const receipt = frames.receive();
  socket.readyState = 3;
  socket.dispatchEvent(
    Object.assign(new Event("close"), {
      code: 1007,
      reason: "content digest mismatch",
    })
  );
  await expect(receipt).rejects.toThrow("content digest mismatch");
  expect(frames.canApply()).toBe(false);
});

it.each([
  [1002, 400],
  [1007, 422],
  [1008, 403],
  [1009, 413],
])(
  "preserves terminal File System close code %i while waiting for a receipt",
  async (code, status) => {
    const socket = new TestSocket("wss://storage.example/storage");
    const frames = fileSystemFrames(socket as unknown as WebSocket, new AbortController().signal);
    const receipt = frames.receive();
    socket.readyState = 3;
    socket.dispatchEvent(Object.assign(new Event("close"), { code, reason: "exchange rejected" }));
    await expect(receipt).rejects.toMatchObject({ status });
    expect(frames.canApply()).toBe(false);
  }
);

describe("StorageClient", () => {
  it("reuses only a live SQL capability on an outage and forgets it after denial", async () => {
    const now = vi.spyOn(Date, "now").mockReturnValue(10_000);
    try {
      const fetch = vi
        .fn<typeof globalThis.fetch>()
        .mockResolvedValueOnce(Response.json({ access_token: "write-token", expires_in: 60 }))
        .mockResolvedValue(new Response(null, { status: 502 }));
      const client = new StorageClient({
        idpBaseUrl: "https://idp.example/idp",
        storageBaseUrl: "https://storage.example/storage",
        clientId: "example-client",
        bearerToken: () => "user-token",
        fetch,
      });
      const write = () => client.getRetainedSqlSyncToken(["read", "write"]);
      await expect(write()).resolves.toBe("write-token");
      await expect(write()).resolves.toBe("write-token");
      await expect(client.getRetainedSqlSyncToken(["read"])).rejects.toThrow("502");
      fetch.mockResolvedValueOnce(new Response(null, { status: 403 }));
      await expect(write()).rejects.toThrow("403");
      await expect(write()).rejects.toThrow("502");
      fetch.mockResolvedValueOnce(Response.json({ access_token: "next-token", expires_in: 60 }));
      await expect(write()).resolves.toBe("next-token");
      now.mockReturnValue(70_000);
      await expect(write()).rejects.toThrow("502");
    } finally {
      now.mockRestore();
    }
  });

  it("does not expose obsolete SQL handle methods", () => {
    const client = new StorageClient({
      idpBaseUrl: "https://idp.example/idp",
      storageBaseUrl: "https://storage.example/storage",
      clientId: "example-client",
      bearerToken: () => "user-token",
    });
    const methods = Object.getOwnPropertyNames(Object.getPrototypeOf(client));

    expect(storageClientApi).not.toHaveProperty("SqlDatabaseHandle");
    expect(methods.includes("createSqlDatabase")).toBe(false);
    expect(methods.includes("openSqlDatabase")).toBe(false);
  });

  it("claims only the caller's grant through the generated client", async () => {
    const fetch = vi
      .fn<typeof globalThis.fetch>()
      .mockResolvedValueOnce(Response.json({ access_token: "grant-token" }))
      .mockResolvedValueOnce(new Response(null, { status: 204 }));
    const client = new StorageClient({
      idpBaseUrl: "https://idp.example/idp",
      storageBaseUrl: "https://storage.example/storage",
      clientId: "example-client",
      bearerToken: () => "user-token",
      fetch,
    });
    await client.claimResourceGrant("filesystem", "resource-id");
    const [exchange, resource] = fetch.mock.calls;
    const body = new URLSearchParams(String(exchange?.[1]?.body));
    expect(body.get("resource")).toBe("storage:filesystems");
    expect(body.get("authorization_details")).toBe(
      JSON.stringify([{ type: "storage", actions: ["write"] }])
    );
    expect(resource?.[0]).toBe(
      "https://storage.example/storage/grants/filesystem/resource-id/claim"
    );
    expect(resource?.[1]).toMatchObject({
      method: "PUT",
      headers: { Authorization: "Bearer grant-token" },
      body: undefined,
    });
  });

  it("submits the member public key and wraps the grant through the generated client", async () => {
    const fetch = vi
      .fn<typeof globalThis.fetch>()
      .mockResolvedValueOnce(Response.json({ access_token: "grant-token" }))
      .mockResolvedValueOnce(new Response(null, { status: 204 }))
      .mockResolvedValueOnce(Response.json({ access_token: "owner-token" }))
      .mockResolvedValueOnce(new Response(null, { status: 204 }));
    const client = new StorageClient({
      idpBaseUrl: "https://idp.example/idp",
      storageBaseUrl: "https://storage.example/storage",
      clientId: "example-client",
      bearerToken: () => "user-token",
      fetch,
    });
    await client.submitResourceGrantPublicKey("sql", "resource-id", "AQQ=");
    await client.wrapResourceGrant("sql", "resource-id", "member", "AQI=");
    const [, submit, , wrap] = fetch.mock.calls;
    expect(submit?.[0]).toBe("https://storage.example/storage/grants/sql/resource-id/public-key");
    expect(submit?.[1]).toMatchObject({
      method: "PUT",
      body: JSON.stringify({ publicKey: "AQQ=" }),
    });
    expect(wrap?.[0]).toBe("https://storage.example/storage/grants/sql/resource-id/wrapped-key");
    expect(wrap?.[1]).toMatchObject({
      method: "PUT",
      headers: { Authorization: "Bearer owner-token" },
      body: JSON.stringify({ memberSubject: "member", wrappedKey: "AQI=" }),
    });
  });

  it.each([
    {
      method: "POST",
      path: "/kv",
      action: "write",
      run: (client: StorageClient, signal: AbortSignal) => client.createKvStore("Example", signal),
      result: { id: "store-id", name: "Example" },
      status: 201,
    },
    {
      method: "GET",
      path: "/kv",
      action: "read",
      run: (client: StorageClient, signal: AbortSignal) => client.listKvStores(signal),
      result: [{ id: "store-id", name: "Example" }],
      status: 200,
    },
    {
      method: "GET",
      path: "/kv/store-id",
      action: "read",
      run: (client: StorageClient, signal: AbortSignal) => client.openKvStore("store-id", signal),
      result: { id: "store-id", name: "Example", applicationId: "app-id" },
      status: 200,
    },
    {
      method: "DELETE",
      path: "/kv/store-id",
      action: "write",
      run: (client: StorageClient, signal: AbortSignal) => client.deleteKvStore("store-id", signal),
      result: undefined,
      status: 204,
    },
  ])(
    "uses the KV catalog for $method $path",
    async ({ method, path, action, run, result, status }) => {
      const fetch = vi
        .fn<typeof globalThis.fetch>()
        .mockResolvedValueOnce(Response.json({ access_token: "kv-token" }))
        .mockResolvedValueOnce(
          result === undefined ? new Response(null, { status }) : Response.json(result, { status })
        );
      const client = new StorageClient({
        idpBaseUrl: "https://idp.example/idp",
        storageBaseUrl: "https://storage.example/storage",
        clientId: "example-client",
        bearerToken: () => "user-token",
        fetch,
      });
      const { signal } = new AbortController();
      await expect(run(client, signal)).resolves.toEqual(result);
      expect(fetch).toHaveBeenCalledTimes(2);
      const [exchange, resource] = fetch.mock.calls;
      expect(exchange?.[0]).toBe("https://idp.example/idp/oauth2/token");
      expect(exchange?.[1]?.signal).toBe(signal);
      const body = new URLSearchParams(String(exchange?.[1]?.body));
      expect(body.get("resource")).toBe("storage:kv");
      expect(body.get("authorization_details")).toBe(
        JSON.stringify([{ type: "storage", actions: [action] }])
      );
      expect(resource?.[0]).toBe(`https://storage.example/storage${path}`);
      expect(resource?.[1]).toMatchObject({
        method,
        signal,
        headers: { Authorization: "Bearer kv-token" },
      });
      expect(resource?.[1]?.body).toBe(
        method === "POST" ? JSON.stringify({ name: "Example" }) : undefined
      );
    }
  );

  it.each(["list", "create"])(
    "%s cancellation while obtaining the bearer sends no exchange or resource request",
    async (operation) => {
      let release!: (token: string) => void;
      const token = new Promise<string>((resolve) => {
        release = resolve;
      });
      const bearerToken = vi.fn(() => token);
      const fetch = vi.fn();
      const client = new StorageClient({
        idpBaseUrl: "https://idp.example/idp",
        storageBaseUrl: "https://storage.example/storage",
        clientId: "password-manager-web",
        bearerToken,
        fetch,
      });
      const controller = new AbortController();
      const pending =
        operation === "list"
          ? client.listFileSystems(controller.signal)
          : client.createFileSystem("Example", controller.signal);
      expect(bearerToken).toHaveBeenCalledOnce();
      controller.abort();
      release("obsolete-user-token");
      await expect(pending).rejects.toMatchObject({ name: "AbortError" });
      expect(fetch).not.toHaveBeenCalled();
    }
  );

  it("passes cancellation to exchange and resource requests without pretending to undo an already-sent creation", async () => {
    let release!: (response: Response) => void;
    const held = new Promise<Response>((resolve) => {
      release = resolve;
    });
    const fetch = vi
      .fn()
      .mockResolvedValueOnce(Response.json({ access_token: "storage-token" }))
      .mockReturnValueOnce(held);
    const client = new StorageClient({
      idpBaseUrl: "https://idp.example/idp",
      storageBaseUrl: "https://storage.example/storage",
      clientId: "password-manager-web",
      bearerToken: () => "user-token",
      fetch,
    });
    const controller = new AbortController();
    const pending = client.createFileSystem("Example", controller.signal);
    await vi.waitFor(() => expect(fetch).toHaveBeenCalledTimes(2));
    expect(fetch.mock.calls.map((call) => call[1].signal)).toEqual([
      controller.signal,
      controller.signal,
    ]);
    controller.abort();
    release(Response.json({ id: "created", name: "Example" }));
    await expect(pending).resolves.toEqual({
      id: "created",
      name: "Example",
    });
    expect(fetch).toHaveBeenCalledTimes(2);
  });
  it.each([
    {
      name: "missing-user",
      subject: "",
      response: new Response(null),
      message: "Missing OIDC access token",
    },
    {
      name: "denied-exchange",
      subject: "user-token",
      response: new Response(null, { status: 403 }),
      message: "Storage token exchange failed: 403",
    },
    {
      name: "missing-issued-token",
      subject: "user-token",
      response: Response.json({}),
      message: "Storage token exchange returned no access token",
    },
  ])("does not request a catalog or socket after $name", async ({ subject, response, message }) => {
    const fetch = vi.fn().mockImplementation(async () => response.clone());
    const WebSocket = vi.fn();
    vi.stubGlobal("WebSocket", WebSocket);
    const client = new StorageClient({
      idpBaseUrl: "https://idp.example/idp",
      storageBaseUrl: "https://storage.example/storage",
      clientId: "password-manager-web",
      bearerToken: () => subject,
      fetch,
    });
    await expect(client.listFileSystems()).rejects.toThrow(message);
    await expect(client.openSocket("01900000-0000-7000-8000-000000000001")).rejects.toThrow(
      message
    );
    expect(fetch.mock.calls.map(([url]) => new URL(String(url)).href)).toEqual(
      subject
        ? ["https://idp.example/idp/oauth2/token", "https://idp.example/idp/oauth2/token"]
        : []
    );
    expect(WebSocket).not.toHaveBeenCalled();
  });

  it.each([
    "ftp://idp.example/idp",
    "https://user:password@idp.example/idp",
    "https://idp.example/idp?query=true",
    "https://idp.example/idp#fragment",
  ])("rejects invalid service base %s without transmitting the bearer", async (idpBaseUrl) => {
    const fetch = vi.fn();
    const client = new StorageClient({
      idpBaseUrl,
      storageBaseUrl: "https://storage.example/storage",
      clientId: "password-manager-web",
      bearerToken: () => "user-token",
      fetch,
    });
    await expect(client.listFileSystems()).rejects.toThrow();
    expect(fetch).not.toHaveBeenCalled();
  });

  it("surfaces current catalog authorization denial instead of claiming an empty catalog", async () => {
    const fetch = vi
      .fn()
      .mockResolvedValueOnce(Response.json({ access_token: "read-token" }))
      .mockResolvedValueOnce(new Response(null, { status: 403 }));
    const client = new StorageClient({
      idpBaseUrl: "https://idp.example/idp",
      storageBaseUrl: "https://storage.example/storage",
      clientId: "password-manager-web",
      bearerToken: () => "user-token",
      fetch,
    });
    await expect(client.listFileSystems()).rejects.toThrow("Filesystem list failed: 403");
    expect(fetch).toHaveBeenCalledTimes(2);
  });
  it.each(["", "/"])(
    "uses write-only filesystem creation with service-base trailing slash %s",
    async (slash) => {
      const fetch = vi
        .fn()
        .mockResolvedValueOnce(Response.json({ access_token: "write-token" }))
        .mockResolvedValueOnce(
          Response.json({ id: "filesystem-id", name: "Vault" }, { status: 201 })
        );
      const client = new StorageClient({
        idpBaseUrl: new URL(`https://idp.example/deployment/idp${slash}`),
        storageBaseUrl: new URL(`https://storage.example/deployment/storage${slash}`),
        clientId: "password-manager-web",
        bearerToken: () => "user-token",
        fetch,
      });
      expect(await client.createFileSystem("Vault")).toEqual({
        id: "filesystem-id",
        name: "Vault",
      });
      expect(fetch.mock.calls.map(([url]) => new URL(String(url)).href)).toEqual([
        "https://idp.example/deployment/idp/oauth2/token",
        "https://storage.example/deployment/storage/filesystems",
      ]);
      const body = fetch.mock.calls[0]?.[1]?.body as URLSearchParams;
      expect(body.get("resource")).toBe("storage:filesystems");
      expect(JSON.parse(body.get("authorization_details") ?? "null")).toEqual([
        { type: "storage", actions: ["write"] },
      ]);
      expect(fetch.mock.calls[1]?.[1]).toEqual({
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          Authorization: "Bearer write-token",
        },
        body: '{"name":"Vault"}',
      });
    }
  );

  it("uses the Storage socket base and sends current read/write requests without a legacy envelope", async () => {
    vi.stubGlobal("WebSocket", TestSocket);
    const fetch = vi.fn().mockResolvedValue(Response.json({ access_token: "socket-token" }));
    const client = new StorageClient({
      idpBaseUrl: "https://idp.example/idp",
      storageBaseUrl: "https://storage.example/storage/",
      clientId: "password-manager-web",
      bearerToken: () => "user-token",
      fetch,
    });
    const socket = await client.openSocket("01900000-0000-7000-8000-000000000001");
    expect(TestSocket.last.url).toBe(
      "wss://storage.example/storage?access_token=socket-token&filesystem_id=01900000-0000-7000-8000-000000000001"
    );
    expect(String(fetch.mock.calls[0]?.[0])).toBe("https://idp.example/idp/oauth2/token");
    const body = fetch.mock.calls[0]?.[1]?.body as URLSearchParams;
    expect(body.get("resource")).toBe("storage:filesystems");
    expect(JSON.parse(body.get("authorization_details") ?? "null")).toEqual([
      { type: "storage", actions: ["read", "write"] },
    ]);
    expect(
      await Promise.all([
        socket.request({ type: "read", path: "secrets/secret.json" }),
        socket.request({
          type: "write",
          path: "secrets/secret.json",
          content: [42],
        }),
      ])
    ).toEqual([
      { type: "read", content: [42] },
      {
        type: "written",
        entry: {
          name: "secret.json",
          hash: "hash",
          size: 1,
          local: true,
        },
      },
    ]);
    expect(TestSocket.last.send.mock.calls).toEqual([
      ['{"type":"read","path":"secrets/secret.json"}'],
      ['{"type":"write","path":"secrets/secret.json","content":[42]}'],
    ]);
    socket.close();
    expect(TestSocket.last.close).toHaveBeenCalledOnce();
  });
  it("exchanges an access token before listing filesystems", async () => {
    const shared = {
      id: "shared-id",
      name: "Shared",
      ownerSubject: "owner",
      memberRole: "read-only",
    };
    const fetch = vi
      .fn()
      .mockResolvedValueOnce(Response.json({ access_token: "storage-token" }))
      .mockResolvedValueOnce(Response.json([{ id: "filesystem-id", name: "Vault" }, shared]));
    const client = new StorageClient({
      idpBaseUrl: "https://idp.example/idp",
      storageBaseUrl: "https://storage.example/storage",
      clientId: "password-manager-web",
      bearerToken: () => "user-token",
      fetch,
    });

    await expect(client.listFileSystems()).resolves.toEqual([
      { id: "filesystem-id", name: "Vault" },
      shared,
    ]);
    const exchange = fetch.mock.calls[0];
    expect(String(exchange?.[0])).toBe("https://idp.example/idp/oauth2/token");
    const body = exchange?.[1]?.body as URLSearchParams;
    expect(body.get("grant_type")).toBe("urn:ietf:params:oauth:grant-type:token-exchange");
    expect(body.get("subject_token")).toBe("user-token");
    expect(body.get("resource")).toBe("storage:filesystems");
    expect(body.has("audience")).toBe(false);
    expect(body.has("scope")).toBe(false);
    expect(body.get("subject_token_type")).toBe("urn:ietf:params:oauth:token-type:access_token");
    expect(String(fetch.mock.calls[1]?.[0])).toBe("https://storage.example/storage/filesystems");
    expect(JSON.parse(body.get("authorization_details") ?? "null")).toEqual([
      { type: "storage", actions: ["read"] },
    ]);
    expect(fetch.mock.calls[1]?.[1]?.headers).toEqual({
      Authorization: "Bearer storage-token",
    });
  });
});

it("explicit SQL operations use database exchange and prefixed authorized HTTP without replay", async () => {
  const fetch = vi
    .fn()
    .mockResolvedValueOnce(Response.json({ access_token: "database-token" }))
    .mockResolvedValueOnce(Response.json({ id: "db-one", name: "Label" }))
    .mockResolvedValueOnce(Response.json({ access_token: "read-token" }))
    .mockResolvedValueOnce(
      Response.json({
        results: [
          {
            columns: ["content"],
            rows: [[{ type: "text", value: "record" }]],
          },
        ],
      })
    );
  const client = new StorageClient({
    idpBaseUrl: "https://idp.test/custom/idp",
    storageBaseUrl: "https://storage.test/custom/storage",
    clientId: "web",
    bearerToken: () => "user-token",
    fetch,
  });
  expect(fetch).not.toHaveBeenCalled();
  await expect(
    client.ensureDatabase({ creationKey: "chosen", name: "Label" })
  ).resolves.toMatchObject({ id: "db-one" });
  await expect(
    client.executeSql(
      "db-one",
      {
        statements: [{ sql: "SELECT content FROM records", params: [] }],
      },
      ["read"]
    )
  ).resolves.toMatchObject({
    results: [{ rows: [[{ type: "text", value: "record" }]] }],
  });
  expect(fetch.mock.calls.map(([url]) => String(url))).toEqual([
    "https://idp.test/custom/idp/oauth2/token",
    "https://storage.test/custom/storage/databases/ensure",
    "https://idp.test/custom/idp/oauth2/token",
    "https://storage.test/custom/storage/databases/db-one/sql",
  ]);
  for (const index of [0, 2]) {
    const body = new URLSearchParams(fetch.mock.calls[index][1].body);
    expect(body.get("resource")).toBe("storage:databases");
    expect(body.get("subject_token")).toBe("user-token");
  }
  expect(
    JSON.parse(new URLSearchParams(fetch.mock.calls[2][1].body).get("authorization_details") ?? "")
  ).toEqual([{ type: "storage", actions: ["read"] }]);
  expect(fetch.mock.calls[1][1].method).toBe("PUT");
  expect(fetch.mock.calls[1][1].headers.Authorization).toBe("Bearer database-token");
  expect(fetch.mock.calls[3][1].headers.Authorization).toBe("Bearer read-token");
});

function databaseOperation(client: StorageClient, operation: string, signal?: AbortSignal) {
  switch (operation) {
    case "ensure":
      return client.ensureDatabase({ creationKey: "chosen" }, signal);
    case "create":
      return client.createDatabase("Label", signal);
    case "list":
      return client.listDatabases(signal);
    case "lookup":
      return client.findSqlDatabaseByCreationKey("key", signal);
    case "get":
      return client.getDatabase("db", signal);
    case "delete":
      return client.deleteDatabase("db", signal);
    default:
      return client.executeSql(
        "db",
        { statements: [{ sql: "SELECT id FROM records", params: [] }] },
        ["read"],
        signal
      );
  }
}
it.each(["ensure", "create", "list", "lookup", "get", "delete", "sql"])(
  "database %s cancellation while obtaining bearer cannot send exchange or operation",
  async (operation) => {
    let release!: (token: string) => void;
    const held = new Promise<string>((resolve) => {
      release = resolve;
    });
    const fetch = vi.fn();
    const bearerToken = vi.fn(() => held);
    const client = new StorageClient({
      idpBaseUrl: "https://idp.test/idp",
      storageBaseUrl: "https://storage.test/storage",
      clientId: "web",
      bearerToken,
      fetch,
    });
    const controller = new AbortController();
    const pending = databaseOperation(client, operation, controller.signal);
    expect(bearerToken).toHaveBeenCalledWith(controller.signal);
    controller.abort();
    release("old-token");
    await expect(pending).rejects.toMatchObject({ name: "AbortError" });
    expect(fetch).not.toHaveBeenCalled();
  }
);
it.each(["exchange", "resource"])(
  "database %s network failure gives actionable guidance without generated error text",
  async (stage) => {
    const failure = new TypeError("Failed to fetch");
    const fetch =
      stage === "exchange"
        ? vi.fn().mockRejectedValue(failure)
        : vi
            .fn()
            .mockResolvedValueOnce(Response.json({ access_token: "db-token" }))
            .mockRejectedValueOnce(failure);
    const client = new StorageClient({
      idpBaseUrl: "https://idp.test/idp",
      storageBaseUrl: "https://storage.test/storage",
      clientId: "web",
      bearerToken: () => "user-token",
      fetch,
    });
    await expect(client.listDatabases()).rejects.toMatchObject({
      message: "Storage service is unavailable. Check the Node status and connection, then retry.",
    });
    expect(fetch).toHaveBeenCalledTimes(stage === "exchange" ? 1 : 2);
  }
);

it.each(["ensure", "create", "list", "get", "delete", "sql"])(
  "database %s redacts failures and never automatically replays",
  async (operation) => {
    const fetch = vi
      .fn()
      .mockResolvedValueOnce(Response.json({ access_token: "db-token" }))
      .mockResolvedValueOnce(
        Response.json({ code: "forbidden", details: "credential-bearing-body" }, { status: 403 })
      );
    const client = new StorageClient({
      idpBaseUrl: "https://idp.test/idp",
      storageBaseUrl: "https://storage.test/storage",
      clientId: "web",
      bearerToken: () => "user-token",
      fetch,
    });
    await expect(databaseOperation(client, operation)).rejects.toMatchObject({
      name: "DatabaseOperationError",
      status: 403,
      message: "Database operation failed: 403",
    });
    expect(fetch).toHaveBeenCalledTimes(2);
    const body = new URLSearchParams(fetch.mock.calls[0][1].body);
    expect(body.get("resource")).toBe("storage:databases");
    expect(JSON.parse(body.get("authorization_details") ?? "")).toEqual([
      {
        type: "storage",
        actions: [["ensure", "create", "delete"].includes(operation) ? "write" : "read"],
      },
    ]);
  }
);
