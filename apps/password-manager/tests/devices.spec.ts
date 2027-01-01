import { expect, type Page, test } from "@playwright/test";
import { extensionUrl, launchExtension } from "./extension-harness.js";
import { createNamedVault, setUpMasterPassword, unlockProfile } from "./vault-flow.js";

const { DEVICES_SIGNAL_PORT = "4182" } = process.env;
/** The build uses this server as the default, instead of the public one. */
const server = `ws://127.0.0.1:${DEVICES_SIGNAL_PORT}`;
const customServer = `ws://localhost:${DEVICES_SIGNAL_PORT}`;
const confirm = (page: Page) => page.getByRole("button", { name: "Confirm device" });
const reject = (page: Page) => page.getByRole("button", { name: "Reject device" });
const empty = (page: Page) => page.getByText("No devices added yet");
const key = (page: Page) => page.getByLabel("This device’s public key").inputValue();

test("each connection server can be replaced, and an unreachable one blocks pairing", async ({
  page,
}) => {
  const replacement = "https://replacement.test";
  await page.route("**/setup/node", (route) => {
    if (new URL(route.request().url()).origin !== replacement) {
      return route.fulfill({ status: 404 });
    }
    return route.fulfill({
      json: { state: "ready", idp: `${replacement}/idp`, storage: `${replacement}/storage` },
    });
  });
  await page.route(`${replacement}/**/health`, (route) => route.fulfill({ status: 200 }));
  await page.goto("/settings");
  const node = page.getByLabel("Sync Server URL", { exact: true });
  const signaling = page.getByLabel("Signaling URL", { exact: true });
  const signIn = page.getByRole("button", { name: "Sign in to sync" });
  const add = page.getByRole("button", { name: "Add a device", exact: true });
  await expect(node).toBeVisible();
  await expect(signIn).toBeDisabled();
  await expect(add).toBeEnabled();
  await expect(signaling).toBeHidden();
  await expect(page.getByRole("button", { name: "Scan invitation" })).toBeEnabled();

  await node.fill("https://example.test/path");
  await page.getByRole("button", { name: "Save Sync Server URL" }).click();
  await expect(node).toBeFocused();
  await expect(node).toHaveAttribute("aria-invalid", "true");
  await expect(node).toHaveAccessibleDescription(/Enter and save.*Enter only the server address/);
  await node.fill(replacement);
  await page.getByRole("button", { name: "Save Sync Server URL" }).click();
  await expect(signIn).toBeEnabled();
  // A configured Node also provides the default signaling server.
  await expect(page.getByText("The connection server did not answer")).toBeVisible();
  await expect(add).toBeDisabled();
  await openOptions(page, "Advanced connection settings");
  await expect(signaling).toHaveValue("wss://replacement.test/signaling");
  await signaling.fill(server);
  await page.getByRole("button", { name: "Save signaling URL" }).click();
  await expect(add).toBeEnabled();

  await page.routeWebSocket(`${server}/v1/ws`, (socket) => socket.close());
  await page.reload();
  await expect(signaling).toBeVisible();
  await expect(
    page.getByText("The signaling server did not answer", { exact: false })
  ).toBeVisible();
  await expect(add).toBeDisabled();
  await expect(signIn).toBeEnabled();
});

async function openOptions(page: Page, name: string) {
  const summary = page.locator("summary").filter({ hasText: name });
  await expect(summary).toBeVisible();
  if (!(await summary.evaluate((element) => (element.parentElement as HTMLDetailsElement).open))) {
    await summary.click();
  }
}

async function settings(page: Page) {
  await page.goto("/settings");
  await expect(page.getByRole("button", { name: "Add a device", exact: true })).toBeEnabled();
}

async function saveSignalingUrl(page: Page, url: string) {
  await openOptions(page, "Advanced connection settings");
  const input = page.getByLabel("Signaling URL");
  await expect(input).toBeVisible();
  await input.fill(url);
  await page.getByRole("button", { name: "Save signaling URL" }).click();
  await expect(page.getByText("Signaling URL saved")).toBeVisible();
}

/** One click: a new private sync code, direct sync on, and the code on screen. */
async function start(page: Page) {
  await openOptions(page, "Use a sync code instead");
  await page.getByRole("button", { name: "Create a new room" }).click();
  // Rewriting the sync scope opens the shared database; a cold browser needs time for it.
  await expect(page.getByText("Device sync is on.")).toBeVisible({
    timeout: 20_000,
  });
  const code = await page.getByLabel("Sync code").inputValue();
  expect(code.split(" ")).toHaveLength(12);
  return code;
}

/** Joins the sync code that another device created. Direct sync switches on too. */
async function useCode(page: Page, code: string) {
  await page.goto("/settings");
  await joinRoom(page, code);
}

async function joinRoom(page: Page, code: string) {
  await openOptions(page, "Use a sync code instead");
  await page.getByRole("button", { name: "I have a sync code" }).click();
  await page.getByLabel("Sync code").fill(code);
  await page.getByRole("button", { name: "Join this room" }).click();
  await expect(page.getByText("Device sync is on.")).toBeVisible({
    timeout: 20_000,
  });
}

async function invite(page: Page) {
  await page.getByRole("button", { name: "Add a device" }).click();
  await expect(page.getByRole("img", { name: "Pairing QR code" })).toBeVisible();
  return page.getByLabel("Invitation link").inputValue();
}

async function request(first: Page, second: Page, link: string) {
  await second.goto(link);
  await expect(
    second.getByText("On your other device, check the device code and select Confirm device.")
  ).toBeVisible();
  await expect(confirm(first)).toBeVisible();
  await expect(second).toHaveURL(/\/settings\/?$/);
}

function observeRooms(page: Page) {
  const sockets: { joined: string; closed: boolean; sent: string[] }[] = [];
  page.on("websocket", (socket) => {
    if (socket.url() !== `${server}/v1/ws`) return;
    const entry = { joined: "", closed: false, sent: [] as string[] };
    sockets.push(entry);
    socket.on("framesent", ({ payload }) => {
      if (typeof payload !== "string") return;
      const frame = JSON.parse(payload);
      if (frame.type === "join") entry.joined = frame.room;
      else if (frame.type === "send") entry.sent.push(frame.payload.kind);
    });
    socket.on("close", () => {
      entry.closed = true;
    });
  });
  return sockets;
}

type RoomSocket = { joined: string; closed: boolean; sent: readonly string[] };
const pairingKinds = new Set(["request", "accept", "finish", "reject"]);

/** A socket that carried a pairing message, not only WebRTC setup frames. */
function paired(entry: { sent: readonly string[] }) {
  return entry.sent.some((kind) => pairingKinds.has(kind));
}

/** Every pairing message the page sent on any of its Room sockets. */
function sent(sockets: { sent: readonly string[] }[]) {
  return sockets.flatMap((entry) => entry.sent).filter((kind) => pairingKinds.has(kind));
}

function pairedSockets(sockets: RoomSocket[]) {
  return sockets.filter(paired);
}

async function countPeerConnections(page: Page) {
  await page.addInitScript(() => {
    const counts = { rtc: 0 };
    Object.assign(window, { pairingTest: counts });
    window.RTCPeerConnection = new Proxy(window.RTCPeerConnection, {
      construct(target, args, newTarget) {
        counts.rtc++;
        return Reflect.construct(target, args, newTarget);
      },
    });
  });
}

const devices = test.extend<{ first: Page; second: Page }>({
  first: async ({ page }, use) => {
    await countPeerConnections(page);
    await use(page);
  },
  second: async ({ browser, baseURL }, use) => {
    const context = await browser.newContext({ baseURL });
    try {
      const page = await context.newPage();
      await countPeerConnections(page);
      await use(page);
    } finally {
      await context.close();
    }
  },
});

test("a custom server survives a reload and resets to the default", async ({ page }) => {
  await page.goto("/settings");
  const devices = page.getByRole("region", { name: "Devices" });
  await openOptions(page, "Advanced connection settings");
  const input = devices.getByLabel("Signaling URL");
  const save = devices.getByRole("button", { name: "Save signaling URL" });
  const reset = devices.getByRole("button", { name: "Use default server" });
  await expect(input).toHaveValue(server);
  await expect(reset).toHaveCount(0);
  await input.fill("https://example.com/v1/ws");
  await save.click();
  const message = /Enter a secure signaling URL/;
  await expect(page.getByRole("alert").filter({ hasText: message })).toBeVisible();
  await expect(devices.getByText(message)).toHaveCount(0);

  await input.fill(customServer);
  await save.click();
  await expect(page.getByText("Signaling URL saved")).toBeVisible();
  await page.reload();
  await openOptions(page, "Advanced connection settings");
  await expect(input).toHaveValue(customServer);
  await reset.click();
  await expect(input).toHaveValue(server);
  await page.reload();
  await openOptions(page, "Advanced connection settings");
  await expect(input).toHaveValue(server);
  await expect(reset).toHaveCount(0);
});

test("the sync code survives reload and a new sync chain replaces it", async ({ page }) => {
  await settings(page);
  const oldCode = await start(page);
  await page.reload();
  await expect(page.getByText("Device sync is on.")).toBeVisible();
  await openOptions(page, "Sync code and reset options");
  await page.getByRole("button", { name: "Start a new sync chain" }).click();
  await page.setViewportSize({ width: 320, height: 225 });
  const startNew = page.getByRole("button", { name: "Start the new sync chain" });
  await startNew.scrollIntoViewIfNeeded();
  await expect(startNew).toBeInViewport({ ratio: 1 });
  await startNew.click();
  const code = page.getByLabel("Sync code");
  await expect(code).not.toHaveValue(oldCode);
  await expect(code).not.toHaveValue("");
  const newCode = await code.inputValue();
  await page.reload();
  await expect(page.getByText("Device sync is on.")).toBeVisible();
  await expect(code).toHaveValue(newCode);
});

test("two tabs in the same browser profile cannot pair as different devices", async ({ page }) => {
  await settings(page);
  await start(page);
  const otherTab = await page.context().newPage();
  await otherTab.goto("/settings");
  expect(await key(otherTab)).toBe(await key(page));
  await otherTab.goto(await invite(page));
  await expect(
    otherTab.getByText(
      "This invitation is from the same browser profile. Use a different browser profile or device."
    )
  ).toBeVisible();
  await expect(empty(page)).toBeVisible();
  await expect(empty(otherTab)).toBeVisible();
});

devices("an invitation configures direct sync on a fresh profile", async ({ first, second }) => {
  for (const [page, userAgent] of [
    [first, "Mozilla/5.0 (X11; Linux x86_64)"],
    [second, "Mozilla/5.0 (Linux; Android 13) Chrome/140 Mobile Safari/537.36"],
  ] as const) {
    await page.addInitScript((value) => {
      Object.defineProperty(navigator, "userAgent", { value });
    }, userAgent);
  }
  await settings(first);
  // The other device uses the default server and takes this one from the invitation.
  await saveSignalingUrl(first, customServer);
  const link = await invite(first);
  const code = await first.getByLabel("Sync code").inputValue();
  await request(first, second, link);
  await expect(first.getByLabel("Device name (optional)")).toHaveValue("Android phone");
  await confirm(first).click();
  await expect(second.getByText("Device added on this device")).toBeVisible();
  await expect(first.getByText("Pairing complete")).toBeVisible();
  await Promise.all([first.reload(), second.reload()]);
  await expect(first.getByText("Android phone", { exact: true })).toBeVisible();
  await expect(second.getByText("Linux desktop", { exact: true })).toBeVisible();
  await expect(second.getByLabel("Signaling URL")).toHaveValue(customServer);
  await expect(second.getByLabel("Sync code")).toHaveValue(code);
});

devices(
  "a profile can confirm a sync code update after device approval",
  async ({ first, second }) => {
    await Promise.all([settings(first), settings(second)]);
    const [code, otherCode] = await Promise.all([start(first), start(second)]);
    expect(code).not.toBe(otherCode);
    const link = await invite(first);
    expect(decodeURIComponent(link).replaceAll("+", " ")).not.toContain(code);
    await request(first, second, link);
    const dialog = second.getByRole("dialog", { name: "Update sync code?" });
    await expect(dialog).toBeHidden();
    await confirm(first).click();
    await expect(dialog).toBeVisible();
    await expect(second.getByLabel("Sync code", { exact: true })).toHaveValue(otherCode);
    await dialog.getByRole("button", { name: "Update sync code" }).click();
    await expect(second.getByText("Device added on this device")).toBeVisible();
    await expect(second.getByLabel("Sync code")).toHaveValue(code);
  }
);

devices(
  "one invitation needs one local approval and survives reopening",
  async ({ first, second }) => {
    test.setTimeout(60_000);
    const socketsA = observeRooms(first);
    const socketsB = observeRooms(second);
    await settings(first);
    await settings(second);
    const code = await start(first);
    await useCode(second, code);
    const aKey = await key(first);
    const bKey = await key(second);
    expect(aKey).not.toBe(bKey);
    const link = await invite(first);
    // Pairing uses a one-time Room and does not put the sync code in the URL.
    const room = new URL(link).searchParams.get("of-pair") ?? "";
    const [oneTime] = room.split(".");
    expect(room.split(".")).toHaveLength(3);
    await request(first, second, link);
    expect(pairedSockets(socketsA).every(({ joined }) => joined === oneTime)).toBe(true);
    expect(pairedSockets(socketsB).every(({ joined }) => joined === oneTime)).toBe(true);
    expect(sent(socketsB)).toEqual(["request"]);
    await expect(empty(first)).toBeVisible();
    await expect(empty(second)).toBeVisible();
    // Only the announcing device reviews a key; the joining device never confirms.
    await expect(confirm(second)).toBeHidden();
    await first.getByLabel("Device name (optional)").fill("Second browser");
    await confirm(first).click();
    await expect(first.getByText("Second browser", { exact: true })).toBeVisible();
    // The joining device saves its own approval when it verifies the signed accept.
    await expect(second.getByText("Device added on this device", { exact: false })).toBeVisible();
    await expect(first.getByText("Pairing complete")).toBeVisible();
    // One attempt per device, and the whole exchange is the announce, approve, admit flow.
    expect(pairedSockets(socketsA)).toHaveLength(1);
    expect(pairedSockets(socketsB)).toHaveLength(1);
    expect(sent(socketsA)).toEqual(["accept"]);
    expect(sent(socketsB)).toEqual(["request", "finish"]);
    // The user-visible outcome: both approved devices exchange vault history by themselves.
    for (const page of [first, second]) {
      await expect(page.getByText("Direct sync complete")).toBeVisible({
        timeout: 20_000,
      });
      expect(await page.evaluate(() => Reflect.get(window, "pairingTest").rtc)).toBeGreaterThan(0);
      await page.goto("/");
      await expect(page.getByRole("heading", { name: "Create master password" })).toBeVisible();
      await expect(page.getByText("Existing vaults")).toBeHidden();
    }
    const reopened = await second.context().newPage();
    await second.close();
    await reopened.goto("/settings");
    expect(await key(reopened)).toBe(bKey);
    await expect(reopened.getByText("Linux desktop", { exact: true })).toBeVisible();
    await reopened.close();
    await first.goto("/settings");
    expect(await key(first)).toBe(aKey);
    await expect(first.getByText("Second browser", { exact: true })).toBeVisible();
    const localTab = await first.context().newPage();
    await localTab.goto("/settings");
    await expect(localTab.getByText("Second browser", { exact: true })).toBeVisible();
    await first.evaluate(() => {
      const transaction = IDBDatabase.prototype.transaction;
      IDBDatabase.prototype.transaction = function (...args: Parameters<typeof transaction>) {
        const tx = transaction.apply(this, args);
        if (this.name === "password-manager.peer" && tx.mode === "readwrite") {
          IDBDatabase.prototype.transaction = transaction;
          queueMicrotask(() => tx.abort());
        }
        return tx;
      };
    });
    await openOptions(first, "Device options");
    const remove = first.getByRole("button", { name: "Remove device", exact: true });
    const dialog = first.getByRole("dialog", { name: "Remove device" });
    await remove.click();
    await expect(dialog.getByText("Second browser", { exact: true })).toBeVisible();
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(dialog).toBeHidden();
    await expect(remove).toBeVisible();
    await remove.click();
    await dialog.getByRole("button", { name: "Remove device", exact: true }).click();
    await expect(empty(localTab)).toBeVisible();
    await expect(first.getByText(/Device is blocked here/i)).toBeVisible();
    await first.getByRole("button", { name: "Retry removal" }).click();
    await expect(first.getByRole("button", { name: "Retry removal" })).toBeHidden();
    await localTab.close();
    await first.reload();
    await expect(empty(first)).toBeVisible();
  }
);

devices(
  "rejection is local on either side; cancel and expiry end invitations",
  async ({ first, second }) => {
    await settings(first);
    await settings(second);
    const code = await start(first);
    await useCode(second, code);
    const rejected = await invite(first);
    await request(first, second, rejected);
    await reject(first).click();
    await expect(second.getByText("Pairing rejected")).toBeVisible();
    await first
      .getByRole("status")
      .filter({ hasText: "Pairing rejected" })
      .getByRole("button", { name: "Dismiss notification" })
      .click();
    await expect(first.getByText("Pairing rejected")).toBeHidden();
    await expect(empty(first)).toBeVisible();
    await expect(empty(second)).toBeVisible();

    const declined = await invite(first);
    expect(declined).not.toBe(rejected);
    await request(first, second, declined);
    await second.getByRole("button", { name: "Cancel pairing" }).click();
    await expect(first.getByText("Pairing rejected")).toBeVisible();
    await expect(empty(first)).toBeVisible();
    await expect(empty(second)).toBeVisible();

    const canceled = await invite(first);
    await request(first, second, canceled);
    await first.getByRole("button", { name: "Cancel pairing" }).click();
    await expect(second.getByText("Pairing incomplete", { exact: false })).toBeVisible();
    await expect(empty(first)).toBeVisible();
    await expect(empty(second)).toBeVisible();

    await first.clock.install();
    const expired = await invite(first);
    await first.clock.fastForward(5 * 60_000);
    await expect(first.getByText("Invitation expired", { exact: false })).toBeVisible();
    await second.goto(expired);
    await expect(second.getByText("Invitation is no longer available")).toBeVisible();
    await expect(empty(first)).toBeVisible();
    await expect(empty(second)).toBeVisible();

    // The joining device has nothing to confirm: the announcing device completes pairing.
    await request(first, second, await invite(first));
    await expect(confirm(second)).toBeHidden();
    await confirm(first).click();
    await expect(first.getByText("Pairing complete")).toBeVisible();
    await expect(second.getByText("Linux desktop", { exact: true })).toBeVisible();
    await expect(first.getByText("Linux desktop", { exact: true })).toBeVisible();
  }
);

devices(
  "Room discovery does not grant approval; pasted approval stays when a peer leaves",
  async ({ first, second }) => {
    await settings(first);
    await settings(second);
    const code = await start(first);
    await useCode(second, `  ${code.toUpperCase()}  `);
    await expect(empty(first)).toBeVisible();
    await expect(first.getByText("Manual device approval", { exact: true })).toBeHidden();
    await openOptions(first, "Advanced connection settings");
    await openOptions(first, "Manual device approval");
    await first.getByLabel("Paste public key").fill(await key(second));
    await first.getByRole("button", { name: "Review key" }).click();
    await expect(empty(first)).toBeVisible();
    await confirm(first).click();
    await expect(first.getByText("Seen recently")).toBeVisible();
    await expect(empty(second)).toBeVisible();
    await second.close();
    await expect(first.getByText("Waiting for this device")).toBeVisible();
    await expect(first.getByText("Unnamed device", { exact: true })).toBeVisible();
  }
);

devices("a lost acknowledgment approves neither device", async ({ first, second }) => {
  await first.routeWebSocket(`${server}/v1/ws`, (client) => {
    const endpoint = client.connectToServer();
    client.onMessage((message) => {
      if (JSON.parse(String(message)).payload?.kind !== "accept") endpoint.send(message);
    });
  });
  await settings(first);
  await settings(second);
  const code = await start(first);
  await useCode(second, code);
  await request(first, second, await invite(first));
  await confirm(first).click();
  await expect(first.getByText("Waiting for the other device to accept")).toBeVisible();
  await expect(empty(first)).toBeVisible();
  await expect(
    second.getByText("On your other device, check the device code and select Confirm device.")
  ).toBeVisible();
  await expect(confirm(second)).toBeHidden();
  await first.getByRole("button", { name: "Cancel pairing" }).click();
  await expect(second.getByText("Pairing incomplete", { exact: false })).toBeVisible();
  await expect(empty(second)).toBeVisible();
});

devices(
  "scans a QR code after ignoring unrelated and unsigned introductions",
  async ({ first, second }) => {
    await settings(first);
    await settings(second);
    const code = await start(first);
    await useCode(second, code);
    const link = await invite(first);
    const [oneTime, target] = (new URL(link).searchParams.get("of-pair") ?? "").split(".");
    const publicKey = await key(second);
    const response = await second.evaluate(
      async ({ server, room: oneTime, target, publicKey }) => {
        async function send(roomId: string | undefined) {
          const socket = new WebSocket(`${server}/v1/ws`);
          try {
            return await new Promise<string>((resolve, reject) => {
              socket.onerror = () => reject(new Error("Test Room disconnected"));
              socket.onopen = () =>
                socket.send(
                  JSON.stringify({ type: "join", room: roomId, metadata: { publicKey } })
                );
              socket.onmessage = ({ data }) => {
                const frame = JSON.parse(data);
                if (frame.type !== "joined") {
                  resolve(frame.code);
                  return;
                }
                socket.send(
                  JSON.stringify({
                    type: "send",
                    to: target,
                    payload: {
                      protocol: "of/direct-peer-pairing/v1",
                      kind: "request",
                      publicKey,
                      signature: "0".repeat(128),
                    },
                  })
                );
                // A second, invalid address serves as a delivery barrier in the real service.
                socket.send(JSON.stringify({ type: "send", to: frame.id, payload: {} }));
              };
            });
          } finally {
            socket.close();
          }
        }
        return [await send("0".repeat(64)), await send(oneTime)];
      },
      { server, room: oneTime, target, publicKey }
    );
    expect(response).toEqual(["unavailable", "unavailable"]);
    await expect(confirm(first)).toBeHidden();
    await expect(empty(first)).toBeVisible();
    const qr = await first.getByRole("img", { name: "Pairing QR code" }).getAttribute("src");
    if (!qr) throw new Error("Invitation QR code has no image");
    await second.evaluate(async (source) => {
      const image = new Image();
      image.src = source;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = image.width * 2;
      const context = canvas.getContext("2d");
      if (!context) throw new Error("Could not draw QR code");
      navigator.mediaDevices.getUserMedia = async () => {
        const stream = canvas.captureStream(15);
        const timer = setInterval(() => {
          if (!stream.active) clearInterval(timer);
          else {
            context.fillStyle = "white";
            context.fillRect(0, 0, canvas.width, canvas.height);
            context.drawImage(image, image.width / 2, image.height / 2);
          }
        }, 70);
        return stream;
      };
    }, qr);
    await second.getByRole("button", { name: "Scan invitation" }).click();
    await expect(confirm(first)).toBeVisible();
    await expect(
      second.getByText("On your other device, check the device code and select Confirm device.")
    ).toBeVisible();
    await expect(empty(first)).toBeVisible();
    await expect(empty(second)).toBeVisible();
    await confirm(first).click();
    await expect(first.getByText("Pairing complete")).toBeVisible();
    await expect(second.getByText("Linux desktop", { exact: true })).toBeVisible();
  }
);

async function openVault(page: Page, name: string, password: string, home = "/") {
  await page.goto(home);
  await unlockProfile(page, password);
  await page.getByRole("button", { name, exact: true }).click();
  await expect(page.getByRole("button", { name: "New item" })).toBeVisible();
}

async function addNote(page: Page, name: string) {
  await page.getByRole("button", { name: "New item" }).click();
  await page.getByRole("menuitem", { name: "New secure note" }).click();
  await page.getByLabel("Name", { exact: true }).fill(name);
  await page.getByLabel("Notes", { exact: true }).fill(`Private note: ${name}`);
  await page.getByRole("button", { name: "Create item", exact: true }).click();
  await expect(page.getByRole("button", { name, exact: true })).toBeVisible();
}

devices(
  "explicit Room consent restores a locked vault and merges offline edits",
  async ({ first, second }) => {
    test.setTimeout(120_000);
    const password = "synthetic vault password";
    await first.goto("/");
    await setUpMasterPassword(first, password);
    await createNamedVault(first, "Direct vault");
    await addNote(first, "Original note");
    const localOnly = first.getByText("This vault is only on this device");
    await expect(localOnly).toBeVisible();
    // The lock control lives in the navigation sidebar, outside the route navigation.
    await first.getByRole("button", { name: "Lock vault", exact: true }).click();
    await expect(first.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
    const firstSockets = observeRooms(first);
    await settings(first);
    await expect(first.getByText(/Direct vault.*Storage sync stays active/)).toBeVisible();
    await settings(second);
    const code = await start(first);
    await useCode(second, code);
    // Opening the invitation replaces the joining page. Observe its new document's sockets.
    const invitation = await invite(first);
    const roomSockets = [firstSockets, observeRooms(second)];
    await request(first, second, invitation);
    await confirm(first).click();
    await expect(first.getByText("Pairing complete")).toBeVisible();
    await expect
      .poll(() =>
        roomSockets.map(
          (sockets) => sockets.filter((socket) => socket.joined && !socket.closed).length
        )
      )
      .toEqual([1, 1]);
    // No sync button: both devices exchange history while they share the Room.
    await expect(second.getByText("Direct sync complete")).toBeVisible({ timeout: 40_000 });
    await expect(first.getByText("Direct sync complete")).toBeVisible();
    await openVault(second, "Direct vault", password);
    await second.getByRole("button", { name: "Original note", exact: true }).click();
    await second.getByRole("button", { name: "Show Notes" }).click();
    await expect(second.getByText("Private note: Original note", { exact: true })).toBeVisible();

    await openVault(first, "Direct vault", password);
    await expect(first.getByRole("button", { name: "Original note", exact: true })).toBeVisible();
    await expect(localOnly).toHaveCount(0);
    await expect(
      first.getByRole("link", { name: "Sync status: Synced 1 approved device", exact: true })
    ).toBeVisible({ timeout: 40_000 });
    // Keep the real signaling path, but hide the roster's unverified presence hint.
    await first.routeWebSocket(`${server}/v1/ws`, (client) => {
      const endpoint = client.connectToServer();
      endpoint.onMessage((message) => {
        const frame = JSON.parse(String(message));
        if (frame.type === "joined") {
          for (const peer of frame.peers) peer.metadata = {};
        } else if (frame.type === "peer_joined") {
          frame.peer.metadata = {};
        }
        client.send(JSON.stringify(frame));
      });
    });
    for (const [page, name] of [
      [first, "First offline note"],
      [second, "Second offline note"],
    ] as const) {
      await page.context().setOffline(true);
      await addNote(page, name);
    }
    for (const page of [first, second]) {
      await page.context().setOffline(false);
      await page.goto("/settings");
      await expect(page.getByText("Device sync is on.")).toBeVisible();
      // Setup is done: the page shows the code card instead of the setup buttons.
      await expect(page.getByRole("button", { name: "Create a new room" })).toBeHidden();
    }
    await expect(first.getByText("Waiting for this device")).toBeVisible();
    // Reconnecting wakes both sessions; no manual request starts the exchange.
    await expect(first.getByText("Direct sync complete")).toBeVisible({ timeout: 40_000 });
    await expect(second.getByText("Direct sync complete")).toBeVisible();
    for (const page of [first, second]) {
      await openVault(page, "Direct vault", password);
      await expect(
        page.getByRole("button", { name: "First offline note", exact: true })
      ).toBeVisible();
      await expect(
        page.getByRole("button", { name: "Second offline note", exact: true })
      ).toBeVisible();
      await page.goto("/");
      await expect(page.getByRole("link", { name: "Sign in to sync" })).toBeHidden();
    }
    await second.routeWebSocket(`${server}/v1/ws`, (socket) => socket.close());
    await openVault(second, "Direct vault", password);
    await expect(
      second.getByRole("link", { name: "Sync status: Needs attention 1 approved device" })
    ).toBeVisible({ timeout: 20_000 });
  }
);

test("extension profiles sync a vault directly through a Room", async ({
  browserName: _browserName,
}, info) => {
  test.setTimeout(90_000);
  const password = "synthetic vault password";
  const vault = "Extension Room vault";
  const note = "Extension Room note";
  const first = await launchExtension(info.outputPath("first-profile"));
  try {
    const second = await launchExtension(info.outputPath("second-profile"));
    try {
      const source = first.popup;
      const target = second.popup;
      await setUpMasterPassword(source, password);
      await createNamedVault(source, vault);
      await addNote(source, note);
      await source.getByRole("button", { name: "Lock vault", exact: true }).click();
      await expect(source.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
      await expect(target.getByRole("heading", { name: "Create master password" })).toBeVisible();
      await expect(target.getByRole("button", { name: vault, exact: true })).toHaveCount(0);

      for (const page of [source, target]) {
        await page.getByRole("link", { name: /^(Settings|Sync and device settings)$/ }).click();
      }
      await joinRoom(target, await start(source));
      const sourceKey = await key(source);
      const targetKey = await key(target);
      expect(sourceKey).not.toBe(targetKey);
      for (const [page, peerKey] of [
        [source, targetKey],
        [target, sourceKey],
      ] as const) {
        await openOptions(page, "Advanced connection settings");
        await openOptions(page, "Manual device approval");
        await page.getByLabel("Paste public key").fill(peerKey);
        await page.getByRole("button", { name: "Review key" }).click();
        await confirm(page).click();
      }

      await expect(target.getByText("Direct sync complete")).toBeVisible({ timeout: 40_000 });
      await openVault(target, vault, password, extensionUrl(second.extensionId));
      await target.getByRole("button", { name: note, exact: true }).click();
      await target.getByRole("button", { name: "Show Notes" }).click();
      await expect(target.getByText(`Private note: ${note}`, { exact: true })).toBeVisible();
    } finally {
      await second.context.close();
    }
  } finally {
    await first.context.close();
  }
});

devices("Room consent survives restart without blocking Storage sign-in", async ({ first }) => {
  await settings(first);
  await start(first);
  await first.reload();
  await expect(first.getByText("Device sync is on.")).toBeVisible();
  await expect(first.getByRole("button", { name: "Create a new room" })).toBeHidden();
  await first.goto("/settings");
  await expect(first.getByRole("button", { name: "Sign in to sync" })).toBeVisible();
});

devices(
  "a retained vault without provenance stays local and cannot bind to a Room",
  async ({ first }) => {
    await first.goto("/");
    await setUpMasterPassword(first, "retained vault password");
    await createNamedVault(first, "Retained vault");
    await expect(first.getByRole("button", { name: "New item" })).toBeVisible();
    // Model a browser that kept the SQL history but lost the local settings.
    await first.evaluate(
      () =>
        new Promise<void>((resolve, reject) => {
          const request = indexedDB.deleteDatabase("ofdb:kv:password-manager.local");
          request.onsuccess = () => resolve();
          request.onerror = () => reject(request.error);
        })
    );
    await settings(first);
    // One click setup reports the provenance limit instead of switching sync on.
    await openOptions(first, "Use a sync code instead");
    await first.getByRole("button", { name: "Create a new room" }).click();
    await expect(first.getByText(/This vault has unknown sync history/)).toBeVisible();
    await expect(first.getByText("Device sync is on.")).toBeHidden();
    await openVault(first, "Retained vault", "retained vault password");
    // Sync sign-in lives in Settings, not on the vault selector.
    await first.goto("/settings");
    await expect(first.getByRole("button", { name: "Sign in to sync" })).toBeVisible();
  }
);
