import { readFileSync } from "node:fs";
import type { DeviceSync, DeviceSyncStatus, OfflineApp } from "@ofsdk/sdk";
import type { Browser, BrowserContext, Page } from "@playwright/test";
import type {} from "./notes/sdk.js";
import { expect, type Signaling, test } from "./test.js";

const origin = "http://127.0.0.1:8193";
const projectServer = "wss://of.nathanfaucett.com/signaling";

declare global {
  interface Window {
    app: OfflineApp;
    invitationSession: import("@ofsdk/sdk").PeerPairing;
    invitationState: string;
    sync: DeviceSync;
    sql: import("@ofsdk/sql").Database;
    files: import("@ofsdk/file-system").FileSystem;
    states: DeviceSyncStatus["state"][];
    refuseRows: boolean;
    iceServers: unknown[];
    running: number;
  }
}

test.use({
  launchOptions: {
    // The default STUN servers get no answer here, so no test needs the internet.
    args: [
      "--host-resolver-rules=MAP stun.l.google.com 127.0.0.1,MAP stun.cloudflare.com 127.0.0.1",
    ],
  },
});

/** Answers for the project's signaling server with the local one. */
async function redirectSignaling(context: BrowserContext, signaling: Signaling) {
  await context.routeWebSocket(new RegExp(`^${projectServer}`), (client) => {
    const server = new WebSocket(client.url().replace(projectServer, signaling.url));
    const waiting: (string | Buffer)[] = [];
    client.onMessage((message) => {
      if (server.readyState === WebSocket.OPEN) server.send(message);
      else waiting.push(message);
    });
    server.onopen = () => {
      for (const message of waiting) server.send(message);
    };
    server.onmessage = ({ data }) => client.send(data as string);
    server.onclose = () => void client.close();
    client.onClose(() => server.close());
  });
}

async function openApp(
  context: BrowserContext,
  { id = "test-app", url, stun }: { id?: string; url: string; stun?: string[] }
) {
  const page = await context.newPage();
  await page.goto(`${origin}/sdk.html`);
  await page.waitForFunction(() => "of" in window);
  const key = await page.evaluate(
    async ({ id, url, stun }) => {
      window.iceServers = [];
      const RTC = window.RTCPeerConnection;
      window.RTCPeerConnection = class extends RTC {
        constructor(config?: RTCConfiguration) {
          super(config);
          window.iceServers.push(config?.iceServers);
        }
      };
      const app = window.of.createOfflineApp({ id });
      window.app = app;
      window.refuseRows = false;
      window.running = 0;
      window.sql = await window.of.Database.open(app.name("records"));
      const client = window.sql.client();
      await client.executeRaw(
        "CREATE TABLE IF NOT EXISTS entries (id TEXT PRIMARY KEY, body TEXT NOT NULL)"
      );
      client.close();
      const deviceId = await app.deviceId();
      window.states = [];
      window.sync = app.syncDevices({
        signalingUrl: url,
        ...(stun ? { stunServers: stun } : {}),
        open: async () => {
          // One tab owns the File System, so a second tab syncs records only.
          window.files ??= await window.of.FileSystem.open(app.name("files"), { peerId: deviceId });
          window.running++;
          return {
            sql: [
              {
                database: window.sql,
                records: [{ table: "entries", identity: "id", envelope: ["body"] }],
                validate: async () => {
                  if (window.refuseRows) throw new Error("Refused rows");
                },
              },
            ],
            files: [{ fileSystem: window.files }],
            close: () => {
              window.running--;
            },
          };
        },
      });
      window.sync.watch(({ state }) => window.states.push(state));
      return deviceId;
    },
    { id, url, stun }
  );
  return { page, key };
}

async function write(page: Page, id: string) {
  await page.evaluate(async (id) => {
    const client = window.sql.client();
    const insert = () =>
      client.executeRaw("INSERT INTO entries VALUES (?, ?) ON CONFLICT (id) DO NOTHING", [
        { type: "text", value: id },
        { type: "text", value: `body ${id}` },
      ]);
    // A sync can commit during the statement.
    await insert().catch(insert);
    client.close();
  }, id);
}

const rows = (page: Page) =>
  page.evaluate(async () => {
    const client = window.sql.client();
    const select = () => client.executeRaw("SELECT id FROM entries ORDER BY id");
    const [result] = await select().catch(select);
    client.close();
    return result?.rows.map(([value]) => (value?.type === "text" ? value.value : undefined));
  });

const file = (page: Page, path: string) =>
  page.evaluate(
    (path) =>
      window.files
        .client()
        .read(path)
        .then(
          (bytes) => new TextDecoder().decode(bytes),
          () => undefined
        ),
    path
  );

const status = (page: Page) =>
  page.evaluate(() => {
    const { state, room, stores, signalingUrl, error } = window.sync.status;
    return {
      state,
      room: room?.id,
      signalingUrl,
      error: error?.message,
      stores: Object.fromEntries(stores.map((store) => [store.name, store.state])),
    };
  });

async function pairByHand(a: { page: Page; key: string }, b: { page: Page; key: string }) {
  const { phrase } = await a.page.evaluate(() => window.sync.createRoom());
  await b.page.evaluate((phrase) => window.sync.joinRoom(phrase), phrase);
  await a.page.evaluate((key) => window.sync.approveDevice(key), b.key);
  await b.page.evaluate((key) => window.sync.approveDevice(key), a.key);
}

async function twoDevices(browser: Browser, options: { url: string; stun?: string[] }) {
  const contexts = [await browser.newContext(), await browser.newContext()] as const;
  const a = await openApp(contexts[0], options);
  const b = await openApp(contexts[1], options);
  return { contexts, a, b };
}

test("the guide shows the exact code of the tested app", () => {
  const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8").trim();
  const guide = read("../offline-app.md");
  expect(guide).toContain(read("notes/main.ts"));
  expect(guide).toContain(read("notes/index.html"));
});

test("the guide's app pairs by link and syncs records and photos with the defaults", async ({
  browser,
  signaling,
}) => {
  test.setTimeout(120_000);
  const [first, second] = await Promise.all([browser.newContext(), browser.newContext()]);
  await Promise.all([first, second].map((context) => redirectSignaling(context, signaling)));
  const a = await first.newPage();
  await a.goto(origin);
  await expect(a.locator("#status")).toHaveText("off");
  await a.getByLabel("Note").fill("milk");
  await a.getByRole("button", { name: "Add", exact: true }).click();
  await expect(a.locator("#notes li")).toHaveText(["milk"]);
  await a.getByRole("button", { name: "Add a device" }).click();
  const link = await a.getByRole("link").getAttribute("href");
  if (!link) throw new Error("No invitation link");

  const b = await second.newPage();
  await b.goto(new URL(link, origin).href);
  await expect(a.locator("#pairing")).toContainText("Check this code");
  await a.getByRole("button", { name: "Approve this device" }).click();
  await expect(b.locator("#pairing")).toHaveText("complete");
  await expect(b.locator("#notes li")).toHaveText(["milk"], { timeout: 30_000 });

  await b.getByLabel("Note").fill("bread");
  await b.getByLabel("Photo").setInputFiles({
    name: "bread.webp",
    mimeType: "image/webp",
    buffer: Buffer.from("not really a photo"),
  });
  await b.getByRole("button", { name: "Add", exact: true }).click();
  await expect(a.locator("#notes li")).toHaveText(["bread (photo)", "milk"], { timeout: 40_000 });
  for (const page of [a, b])
    await expect(page.locator("#status")).toHaveText("synced, records: synced, files: synced", {
      timeout: 30_000,
    });

  // Settings stay on one device; the Room and data survive a reload.
  await a.getByRole("button", { name: "Change order" }).click();
  await expect(a.locator("#notes li")).toHaveText(["milk", "bread (photo)"]);
  await a.reload();
  await expect(a.locator("#notes li")).toHaveText(["milk", "bread (photo)"]);
  await expect(b.locator("#notes li")).toHaveText(["bread (photo)", "milk"]);
  await expect(a.locator("#status")).toContainText("records: synced", { timeout: 30_000 });
});

test("SQL and file connections use the configured STUN servers, and sync without an answer", async ({
  browser,
  signaling,
}) => {
  const stun = ["stun:127.0.0.1:9"];
  const { a, b } = await twoDevices(browser, { url: signaling.url, stun });
  await pairByHand(a, b);
  await write(a.page, "one");
  await a.page.evaluate(() => window.files.client().write("a.txt", new TextEncoder().encode("a")));
  await expect.poll(() => rows(b.page), { timeout: 30_000 }).toEqual(["one"]);
  await expect.poll(() => file(b.page, "a.txt"), { timeout: 30_000 }).toBe("a");
  for (const { page } of [a, b]) {
    const configured = await page.evaluate(() => window.iceServers);
    expect(configured.length).toBeGreaterThan(1);
    for (const servers of configured) expect(servers).toEqual([{ urls: "stun:127.0.0.1:9" }]);
  }
});

test("turning off sync in one tab stops every tab of the app", async ({ browser, signaling }) => {
  const { a, b, contexts } = await twoDevices(browser, { url: signaling.url, stun: [] });
  await pairByHand(a, b);
  await write(a.page, "one");
  await expect.poll(() => rows(b.page), { timeout: 30_000 }).toEqual(["one"]);

  // A second tab shares the binding, but only one tab can own the File System.
  const second = await contexts[0].newPage();
  await second.goto(`${origin}/sdk.html`);
  await second.waitForFunction(() => "of" in window);
  await second.evaluate(async (url) => {
    window.app = window.of.createOfflineApp({ id: "test-app" });
    window.sync = window.app.syncDevices({ signalingUrl: url, open: async () => ({}) });
  }, signaling.url);
  await expect.poll(async () => (await status(second)).room).toBeTruthy();
  await second.evaluate(async () => {
    const room = await window.sync.room();
    if (!room) throw new Error("No Room");
    await window.sync.leaveRoom(room.revision);
  });
  expect(await a.page.evaluate(() => window.running)).toBe(0);
  await expect.poll(async () => (await status(a.page)).state).toBe("off");
  await expect.poll(async () => (await status(second)).state).toBe("off");

  await write(b.page, "after");
  await write(a.page, "local");
  await b.page.waitForTimeout(1500);
  expect(await rows(a.page)).toEqual(["local", "one"]);
  expect(await rows(b.page)).toEqual(["after", "one"]);
});

test("tabs that bind different Rooms at once produce one winner", async ({
  browser,
  signaling,
}) => {
  const context = await browser.newContext();
  const pages = await Promise.all([context.newPage(), context.newPage()]);
  await Promise.all(
    pages.map(async (page) => {
      await page.goto(`${origin}/sdk.html`);
      await page.waitForFunction(() => "of" in window);
      await page.evaluate((url) => {
        window.app = window.of.createOfflineApp({ id: "claims" });
        window.sync = window.app.syncDevices({ signalingUrl: url });
      }, signaling.url);
    })
  );
  const results = await Promise.all(
    pages.map((page) =>
      page.evaluate(() =>
        window.sync.createRoom().then(
          ({ id }) => ({ id }),
          (error: Error) => ({ error: error.message })
        )
      )
    )
  );
  const winner = results.find((result) => "id" in result);
  expect(results).toContainEqual({ error: "This device already syncs in another Room." });
  if (!winner || !("id" in winner)) throw new Error("No tab bound a Room");
  for (const page of pages)
    await expect.poll(async () => (await status(page)).room).toBe(winner.id);
});

test("SQL and file failures are separate, and local edits continue", async ({
  browser,
  signaling,
}) => {
  test.setTimeout(120_000);
  const { a, b } = await twoDevices(browser, { url: signaling.url, stun: [] });
  await b.page.evaluate(() => {
    window.refuseRows = true;
  });
  await pairByHand(a, b);
  await write(a.page, "one");
  await a.page.evaluate(() => window.files.client().write("a.txt", new TextEncoder().encode("a")));
  await expect.poll(() => file(b.page, "a.txt"), { timeout: 40_000 }).toBe("a");
  await expect
    .poll(
      async () => {
        const { state, stores } = await status(b.page);
        return { state, stores };
      },
      { timeout: 40_000 }
    )
    .toEqual({ state: "error", stores: { records: "error", files: "synced" } });
  await write(b.page, "two");
  expect(await rows(b.page)).toEqual(["two"]);
  await b.page.evaluate(() => {
    window.refuseRows = false;
    window.sync.refresh();
  });
  await expect.poll(() => rows(b.page), { timeout: 40_000 }).toEqual(["one", "two"]);
});

test("reports devices that found each other but could not connect", async ({
  browser,
  signaling,
}) => {
  test.setTimeout(120_000);
  const { a, b } = await twoDevices(browser, { url: signaling.url, stun: [] });
  for (const { page } of [a, b])
    await page.evaluate(() => {
      // Without a relay server, this leaves no usable network path.
      const RTC = window.RTCPeerConnection;
      window.RTCPeerConnection = class extends RTC {
        constructor(config?: RTCConfiguration) {
          super({ ...config, iceTransportPolicy: "relay" });
        }
      };
    });
  await pairByHand(a, b);
  await expect.poll(async () => (await status(a.page)).state, { timeout: 60_000 }).toBe("blocked");
  await expect.poll(async () => (await status(b.page)).state, { timeout: 60_000 }).toBe("blocked");
  await write(a.page, "local");
  expect(await rows(a.page)).toEqual(["local"]);
  await signaling.kill();
  await expect
    .poll(async () => (await status(a.page)).state, { timeout: 40_000 })
    .toBe("signaling");
});

test("a saved signaling server overrides the default, survives reload, and resets", async ({
  browser,
  signaling,
}) => {
  const context = await browser.newContext();
  const custom = signaling.url.replace("127.0.0.1", "localhost");
  const first = await openApp(context, { url: signaling.url });
  await expect(
    first.page.evaluate(() => window.sync.useSignalingServer("ws://127.0.0.1:1"))
  ).rejects.toThrow("The signaling server did not answer.");
  await first.page.evaluate((url) => window.sync.useSignalingServer(url), custom);
  await first.page.close();
  const { page } = await openApp(context, { url: signaling.url });
  await expect.poll(async () => (await status(page)).signalingUrl).toBe(custom);
  const room = await page.evaluate(() => window.sync.createRoom());
  expect(room.signalingUrl).toBe(custom);
  await page.evaluate(() => window.sync.useSignalingServer());
  await expect.poll(() => page.evaluate(() => window.sync.status.defaultSignaling)).toBe(true);
  expect((await page.evaluate(() => window.sync.room()))?.signalingUrl).toBe(signaling.url);
});

test("two apps on one origin keep separate Rooms, approvals, and names", async ({
  browser,
  signaling,
}) => {
  const context = await browser.newContext();
  const one = await openApp(context, { id: "app-one", url: signaling.url });
  const two = await openApp(context, { id: "app-two", url: signaling.url });
  expect(one.key).not.toBe(two.key);
  const rooms = await Promise.all(
    [one, two].map(({ page }) => page.evaluate(() => window.sync.createRoom()))
  );
  expect(rooms[0]?.id).not.toBe(rooms[1]?.id);
  await one.page.evaluate(async (key) => window.sync.approveDevice(key), two.key);
  await two.page.evaluate(async (key) => window.sync.approveDevice(key), one.key);
  await one.page.evaluate(async (key) => {
    await window.sync.removeDevice(key);
    const room = await window.sync.room();
    if (room) await window.sync.leaveRoom(room.revision);
  }, two.key);
  await one.page.close();
  await two.page.reload();
  await two.page.close();
  const reopened = await openApp(context, { id: "app-two", url: signaling.url });
  expect(reopened.key).toBe(two.key);
  await expect.poll(async () => (await status(reopened.page)).room).toBe(rooms[1]?.id);
  await expect
    .poll(() =>
      reopened.page.evaluate(() => window.sync.status.devices.map(({ publicKey }) => publicKey))
    )
    .toEqual([one.key]);
  const names = await reopened.page.evaluate(async () => [
    ...(await indexedDB.databases()).map(({ name }) => name ?? ""),
    ...((await navigator.locks.query()).held ?? []).map(({ name }) => name ?? ""),
    ...Object.keys(localStorage),
  ]);
  expect(names.length).toBeGreaterThan(4);
  for (const name of names) expect(name).toMatch(/app-(one|two)\b/);
});

test("local settings give one winner per claim and keep the last commit", async ({ browser }) => {
  const context = await browser.newContext();
  const pages = await Promise.all([context.newPage(), context.newPage()]);
  await Promise.all(
    pages.map(async (page) => {
      await page.goto(`${origin}/sdk.html`);
      await page.waitForFunction(() => "of" in window);
      await page.evaluate(() => {
        window.app = window.of.createOfflineApp({ id: "settings" });
      });
    })
  );
  const claims = await Promise.all(
    pages.map((page, tab) =>
      page.evaluate(
        (tab) =>
          window.app.local
            .update(async (settings) => {
              if ((await settings.get("owner")) !== undefined) throw new Error("Already claimed");
              await settings.set("owner", tab);
            })
            .then(
              () => "won",
              (error: Error) => error.message
            ),
        tab
      )
    )
  );
  expect(claims.toSorted()).toEqual(["Already claimed", "won"]);
  const owner = claims.indexOf("won");
  const [page] = pages;
  await expect(
    page.evaluate(() =>
      window.app.local.update(async (settings) => {
        await settings.set("owner", "lost");
        throw new Error("Interrupted");
      })
    )
  ).rejects.toThrow("Interrupted");
  await Promise.all(
    pages.map((page) =>
      page.evaluate(async () => {
        for (let i = 0; i < 5; i++)
          await window.app.local.update(async (settings) => {
            await settings.set("count", ((await settings.get<number>("count")) ?? 0) + 1);
          });
      })
    )
  );
  await page.reload();
  await page.waitForFunction(() => "of" in window);
  expect(
    await page.evaluate(async () => {
      const { local } = window.of.createOfflineApp({ id: "settings" });
      return [await local.get("owner"), await local.get("count")];
    })
  ).toEqual([owner, 10]);
});

test("two pairings let three profiles sync and propagate a removal", async ({
  browser,
  signaling,
}) => {
  test.setTimeout(240000);
  const options = { url: signaling.url, stun: [] };
  const { a, b, contexts } = await twoDevices(browser, options);
  const c = await openApp(await browser.newContext(), options);
  async function pair(inviter: Page, joining: Page) {
    const invitation = await inviter.evaluate(async () => {
      window.invitationSession = await window.sync.invite();
      window.invitationSession.watch(({ status }) => {
        window.invitationState = status;
      });
      return window.invitationSession.invitation;
    });
    if (!invitation) throw new Error("Missing invitation");
    await joining.evaluate(async (link) => {
      window.invitationSession = await window.sync.accept(link);
      window.invitationSession.watch(({ status }) => {
        window.invitationState = status;
      });
    }, invitation);
    await inviter.waitForFunction(() => window.invitationState === "review");
    await inviter.evaluate(() => window.invitationSession.confirm());
    for (const page of [inviter, joining])
      await page.waitForFunction(() => window.invitationState === "complete");
  }
  await a.page.evaluate(() => window.sync.createRoom());
  await pair(a.page, b.page);
  await write(a.page, "first");
  await expect.poll(() => rows(b.page), { timeout: 45000 }).toEqual(["first"]);
  await pair(b.page, c.page);
  const members = (page: Page) =>
    page.evaluate(() => window.sync.status.devices.map((d) => d.publicKey).sort());
  await expect.poll(() => members(a.page), { timeout: 45000 }).toEqual([b.key, c.key].sort());
  await expect.poll(() => members(c.page), { timeout: 45000 }).toEqual([a.key, b.key].sort());
  await b.page.close();
  await write(c.page, "second");
  await expect.poll(() => rows(a.page), { timeout: 45000 }).toEqual(["first", "second"]);
  const back = await openApp(contexts[1], options);
  expect(back.key).toBe(b.key);
  await expect.poll(() => rows(back.page), { timeout: 45000 }).toEqual(["first", "second"]);
  await a.page.evaluate((key) => window.sync.removeDevice(key), b.key);
  await expect.poll(() => members(a.page), { timeout: 45000 }).toEqual([c.key]);
  await expect.poll(() => members(c.page), { timeout: 45000 }).toEqual([a.key]);
  await write(back.page, "removed");
  await write(a.page, "third");
  await expect.poll(() => rows(c.page), { timeout: 45000 }).toEqual(["first", "second", "third"]);
  expect(await rows(back.page)).toEqual(["first", "removed", "second"]);
});
