import { expect, type Page, test } from "@playwright/test";

const { DEVICES_SIGNAL_PORT = "4184" } = process.env;
const server = `ws://127.0.0.1:${DEVICES_SIGNAL_PORT}`;
/** The client appends the WebSocket path to the saved base URL. */
const socketUrl = `${server}/v1/ws`;
const confirm = (page: Page) => page.getByRole("button", { name: "Confirm device", exact: true });

test("invalid endpoints open advanced settings and block sync", async ({ page }) => {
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
  await expect(signaling).toBeVisible();
  await expect(add).toBeDisabled();
  await expect(page.getByRole("button", { name: "Scan invitation" })).toBeEnabled();

  await node.fill(replacement);
  await page.getByRole("button", { name: "Save Sync Server URL" }).click();
  await expect(signIn).toBeEnabled();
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

async function saveSignalingUrl(page: Page) {
  await page.goto("/settings");
  await openOptions(page, "Advanced connection settings");
  const input = page.getByLabel("Signaling URL");
  await expect(input).toBeVisible();
  await input.fill(server);
  await page.getByRole("button", { name: "Save signaling URL" }).click();
  await expect(page.getByText("Signaling URL saved")).toBeVisible();
}

/** One click: a new private sync code, direct sync on, and the code on screen. */
async function startSync(page: Page) {
  await page.goto("/settings");
  await openOptions(page, "Use a sync code instead");
  await page.getByRole("button", { name: "Create a new room" }).click();
  // Rewriting the sync scope opens the Logger state; a cold browser needs time for it.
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
  await openOptions(page, "Use a sync code instead");
  await page.getByRole("button", { name: "I have a sync code" }).click();
  await page.getByLabel("Sync code").fill(code);
  await page.getByRole("button", { name: "Join this room" }).click();
  await expect(page.getByText("Device sync is on.")).toBeVisible({
    timeout: 20_000,
  });
}

async function pair(first: Page, second: Page, previousCode?: string) {
  await first.goto("/settings");
  await first.getByRole("button", { name: "Add a device" }).click();
  await expect(first.getByRole("img", { name: "Pairing QR code" })).toBeVisible();
  const qr = await first.getByRole("img", { name: "Pairing QR code" }).getAttribute("src");
  if (!qr) throw new Error("Invitation QR code has no image");
  await second.goto("/settings");
  await second.evaluate(async (source) => {
    const image = new Image();
    image.src = source;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = image.width * 2;
    const context = canvas.getContext("2d");
    if (!context) throw new Error("Could not draw the QR code");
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
  await expect(
    second.getByText("On your other device, check the device code and select Confirm device.")
  ).toBeVisible();
  await expect(confirm(first)).toBeVisible();
  await expect(confirm(second)).toBeHidden();
  await confirm(first).click();
  if (previousCode) {
    const dialog = second.getByRole("dialog", { name: "Update sync code?" });
    await expect(dialog).toBeVisible();
    await expect(second.getByLabel("Sync code", { exact: true })).toHaveValue(previousCode);
    await dialog.getByRole("button", { name: "Update sync code" }).click();
  }
  await expect(first.getByText("Pairing complete")).toBeVisible();
  await expect(second.getByText("Device added on this device", { exact: false })).toBeVisible();
}

const png = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  "base64"
);

const devices = test.extend<{ first: Page; second: Page }>({
  first: async ({ page }, use) => {
    await use(page);
  },
  second: async ({ browser, baseURL }, use) => {
    const context = await browser.newContext({ baseURL });
    try {
      const page = await context.newPage();
      await use(page);
    } finally {
      await context.close();
    }
  },
});

test("Devices shows connection settings when no server is set and reports invalid URLs in a popup", async ({
  page,
}) => {
  await page.goto("/settings");
  const devices = page.getByRole("region", { name: "Devices" });
  const input = devices.locator("form").first().getByLabel("Signaling URL");
  await expect(input).toBeVisible();
  await expect(devices.getByRole("button", { name: "Add a device" })).toBeDisabled();
  await expect(devices.getByRole("button", { name: "Scan invitation" })).toBeEnabled();
  await input.fill("https://example.com/v1/ws");
  await devices.getByRole("button", { name: "Save signaling URL" }).click();
  const message = /Enter a secure signaling URL/;
  await expect(page.getByRole("alert").filter({ hasText: message })).toBeVisible();
  await expect(devices.getByText(message)).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Local Data" })).toHaveCount(0);
});

test("open tabs recover the code from the first Room claim", async ({ page }) => {
  await saveSignalingUrl(page);
  await expect(
    page.getByText(/Default workspace.*records and images.*stops server sync/)
  ).toBeVisible();
  const other = await page.context().newPage();
  await other.goto("/settings");
  await expect(other.getByRole("button", { name: "Add a device" })).toBeEnabled();
  const code = await startSync(page);
  await expect(other.getByLabel("Sync code")).toHaveValue(code);
  await expect(other.getByText("Device sync is on.")).toBeVisible();
});

test("the sync code survives reload and a new sync chain replaces it", async ({ page }) => {
  await saveSignalingUrl(page);
  const oldCode = await startSync(page);
  await page.reload();
  await expect(page.getByText("Device sync is on.")).toBeVisible();
  await openOptions(page, "Sync code and reset options");
  await page.getByRole("button", { name: "Start a new sync chain" }).click();
  const dialog = page.getByRole("dialog", { name: "Start a new sync chain" });
  await expect(dialog).toHaveAccessibleDescription(/Devices in the old Room stop syncing/);
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(page.getByLabel("Sync code")).toHaveValue(oldCode);
  await expect(page.getByText("Device sync is on.")).toBeVisible();
  await openOptions(page, "Sync code and reset options");
  await page.getByRole("button", { name: "Start a new sync chain" }).click();
  await dialog.getByRole("button", { name: "Start the new sync chain" }).click();
  const code = page.getByLabel("Sync code");
  await expect(code).not.toHaveValue(oldCode);
  await expect(code).not.toHaveValue("");
  const newCode = await code.inputValue();
  await page.reload();
  await expect(page.getByText("Device sync is on.")).toBeVisible();
  await expect(code).toHaveValue(newCode);
});

test("restart distinguishes commit failure from settings repair failure", async ({ page }) => {
  await saveSignalingUrl(page);
  const oldCode = await startSync(page);
  const code = page.getByLabel("Sync code");
  const dialog = page.getByRole("dialog", { name: "Start a new sync chain" });
  await openOptions(page, "Sync code and reset options");
  const restart = page.getByRole("button", { name: "Start a new sync chain" });
  const confirmRestart = dialog.getByRole("button", { name: "Start the new sync chain" });
  await page.evaluate(() => {
    const put = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (value, key) {
      const request = put.call(this, value, key);
      if (key === "loggerSyncMode") {
        IDBObjectStore.prototype.put = put;
        this.transaction.abort();
      }
      return request;
    };
  });
  await restart.click();
  await confirmRestart.click();
  await expect(page.getByRole("alert").filter({ hasText: /transaction aborted/ })).toBeVisible();
  await expect(code).toHaveValue(oldCode);
  await page.evaluate(() => {
    const put = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (value, key) {
      if (this.transaction.db.name === "ofsdk-peer-store" && key === "settings") {
        const request = put.call(this, value, key);
        this.transaction.abort();
        return request;
      }
      return put.call(this, value, key);
    };
  });
  await confirmRestart.click();
  await expect(dialog).toBeHidden();
  await expect(page.getByText(/Room code saved. Sync setup is incomplete/)).toBeVisible();
  await expect(code).not.toHaveValue(oldCode);
  const newCode = await code.inputValue();
  expect(newCode.split(" ")).toHaveLength(12);
  await page.reload();
  await expect(code).toHaveValue(newCode);
  await expect(page.getByText("Device sync is on.")).toBeVisible();
  await expect(page.getByText(/Room code saved. Sync setup is incomplete/)).toBeHidden();
});

test("the committed code is available even when the peer store cannot open", async ({ page }) => {
  await saveSignalingUrl(page);
  const oldCode = await startSync(page);
  const code = page.getByLabel("Sync code");
  await openOptions(page, "Sync code and reset options");
  await page.getByRole("button", { name: "Start a new sync chain" }).click();
  await page.getByRole("button", { name: "Start the new sync chain" }).click();
  await expect(code).not.toHaveValue(oldCode);
  const committed = await code.inputValue();
  await page.addInitScript(() => {
    const open = IDBFactory.prototype.open;
    IDBFactory.prototype.open = function (name, version) {
      if (name === "ofsdk-peer-store") throw new Error("Injected peer store failure");
      return open.call(this, name, version);
    };
  });
  await page.reload();
  await expect(page.getByText(/Room code saved. Sync setup is incomplete/)).toBeVisible();
  await expect(code).toHaveValue(committed);
});

test("image watcher setup failure closes the real Room socket", async ({ page }) => {
  await saveSignalingUrl(page);
  await startSync(page);
  await page.addInitScript(() => {
    let socketCreated = false;
    window.WebSocket = new Proxy(WebSocket, {
      construct(target, args) {
        const socket = Reflect.construct(target, args);
        socketCreated = true;
        return socket;
      },
    });
    const add = window.addEventListener;
    window.addEventListener = function (
      type: string,
      listener: EventListenerOrEventListenerObject,
      options?: boolean | AddEventListenerOptions
    ) {
      if (type === "pageshow" && socketCreated) throw new Error("Injected image watcher failure");
      return add.call(this, type, listener, options);
    };
  });
  const socket = page.waitForEvent("websocket", (socket) => socket.url() === socketUrl);
  await page.reload();
  const room = await socket;
  await expect(page.getByRole("button", { name: "Retry device sync setup" })).toBeVisible();
  await expect.poll(() => room.isClosed()).toBe(true);
});

test("a writer that cannot queue wakes Room reconciliation", async ({ page }) => {
  await saveSignalingUrl(page);
  const initialSocket = page.waitForEvent("websocket", (socket) => socket.url() === socketUrl);
  const oldCode = await startSync(page);
  const room = await initialSocket;
  await page.evaluate(() => {
    const request = navigator.locks.request;
    navigator.locks.request = new Proxy(request, {
      apply(target, receiver, args) {
        if (args[0] === "logger-room" && !args[1].mode) {
          throw new Error("Injected writer failure");
        }
        return Reflect.apply(target, receiver, args);
      },
    });
  });
  await openOptions(page, "Sync code and reset options");
  await page.getByRole("button", { name: "Start a new sync chain" }).click();
  const replacement = page.waitForEvent("websocket", (socket) => socket.url() === socketUrl);
  await page.getByRole("button", { name: "Start the new sync chain" }).click();
  await expect(
    page.getByRole("alert").filter({ hasText: /Injected writer failure/ })
  ).toBeVisible();
  await expect(page.getByLabel("Sync code")).toHaveValue(oldCode);
  await replacement;
  await expect.poll(() => room.isClosed()).toBe(true);
});

test("a stale restart confirmation cannot replace a Room committed by another tab", async ({
  page,
}) => {
  await saveSignalingUrl(page);
  const oldCode = await startSync(page);
  const tab = await page.context().newPage();
  await tab.goto("/settings");
  for (const current of [page, tab]) {
    await openOptions(current, "Sync code and reset options");
    await current.getByRole("button", { name: "Start a new sync chain" }).click();
  }
  const confirmRestart = (current: Page) =>
    current.getByRole("button", { name: "Start the new sync chain" });
  await confirmRestart(page).click();
  const code = page.getByLabel("Sync code");
  await expect(code).not.toHaveValue(oldCode);
  const newCode = await code.inputValue();
  await expect(tab.getByLabel("Sync code")).toHaveValue(newCode);
  await confirmRestart(tab).click();
  await expect(tab.getByRole("alert").filter({ hasText: /binding changed/ })).toBeVisible();
  await tab.reload();
  await expect(tab.getByLabel("Sync code")).toHaveValue(newCode);
});

test("two tabs in the same browser profile cannot pair as different devices", async ({ page }) => {
  await saveSignalingUrl(page);
  await startSync(page);
  const otherTab = await page.context().newPage();
  await otherTab.goto("/settings");
  const localKey = page.getByLabel("This device’s public key");
  await expect(otherTab.getByLabel("This device’s public key")).toHaveValue(
    await localKey.inputValue()
  );
  await page.getByRole("button", { name: "Add a device" }).click();
  await expect(page.getByRole("img", { name: "Pairing QR code" })).toBeVisible();
  await otherTab.goto(await page.getByLabel("Invitation link").inputValue());
  await expect(
    otherTab.getByText(
      "This invitation is from the same browser profile. Use a different browser profile or device."
    )
  ).toBeVisible();
});

devices(
  "direct Logger sync shares a Log and its records between approved devices",
  async ({ first, second }) => {
    test.setTimeout(120_000);
    await saveSignalingUrl(first);
    const code = await startSync(first);
    await pair(first, second);
    await second.reload();
    await expect(second.getByLabel("Signaling URL")).toHaveValue(server);
    await expect(second.getByLabel("Sync code")).toHaveValue(code);

    await first.goto("/");
    await first.getByRole("button", { name: "New Log" }).click();
    await first.getByRole("button", { name: /Start from blank/ }).click();
    await first.getByLabel("Log Name").fill("Shared Log");
    await first.getByRole("button", { name: "Create Blank Log" }).click();
    await expect(first.getByRole("heading", { name: "Shared Log", exact: true })).toBeVisible();

    // No sync button: both devices exchange records while they share the Room.
    await second.goto("/");
    await expect(second.getByRole("link", { name: "Shared Log", exact: true })).toBeVisible({
      timeout: 40_000,
    });

    await second.getByRole("link", { name: "Settings", exact: true }).click();
    await expect(second.getByText("Direct sync complete")).toBeVisible();
    await expect(second.getByText("Seen recently")).toBeVisible();
    // Applying remote records can queue a final exchange. The session must then stay idle.
    await expect
      .poll(
        () =>
          second.evaluate(
            () =>
              new Promise<boolean>((resolve) => {
                const finish = (idle: boolean) => {
                  clearTimeout(timer);
                  observer.disconnect();
                  resolve(idle);
                };
                const observer = new MutationObserver(() => {
                  if (!document.body.textContent.includes("Direct sync complete")) finish(false);
                });
                const timer = setTimeout(() => finish(true), 6000);
                observer.observe(document.body, {
                  subtree: true,
                  childList: true,
                  characterData: true,
                });
                if (!document.body.textContent.includes("Direct sync complete")) finish(false);
              })
          ),
        { timeout: 30_000 }
      )
      .toBe(true);

    await second.getByRole("button", { name: "New Log" }).click();
    await second.getByRole("button", { name: /Start from blank/ }).click();
    await second.getByLabel("Log Name").fill("Created after reload");
    await second.getByRole("button", { name: "Create Blank Log" }).click();
    await expect(
      first.getByRole("link", { name: "Created after reload", exact: true })
    ).toBeVisible({
      timeout: 40_000,
    });
  }
);

devices("an approved QR invitation can update a different sync code", async ({ first, second }) => {
  await Promise.all([saveSignalingUrl(first), saveSignalingUrl(second)]);
  const [code, previousCode] = await Promise.all([startSync(first), startSync(second)]);
  expect(code).not.toBe(previousCode);
  await pair(first, second, previousCode);
  await expect(second.getByLabel("Sync code")).toHaveValue(code);
});

devices(
  "adds a device in one step, saves a name, and confirms removal",
  async ({ first, second }) => {
    await saveSignalingUrl(first);
    await pair(first, second);
    await expect(second.getByRole("heading", { name: "Sync Server" })).toBeVisible();
    await expect(second.getByRole("button", { name: "Sign in to sync" })).toBeDisabled();

    await openOptions(second, "Device options");
    await second.getByRole("textbox", { name: "Device name", exact: true }).fill("My laptop");
    await second.getByRole("button", { name: "Save name" }).click();
    await second.reload();
    await expect(second.getByText("My laptop", { exact: true })).toBeVisible();
    await openOptions(second, "Device options");
    const remove = second.getByRole("button", { name: "Remove device", exact: true });
    const dialog = second.getByRole("dialog", { name: "Remove device" });
    await remove.click();
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(dialog).toBeHidden();
    await expect(remove).toBeVisible();
    await remove.click();
    await dialog.getByRole("button", { name: "Remove device", exact: true }).click();
    await expect(second.getByText("No devices added yet")).toBeVisible();
  }
);

devices(
  "restart waits for the exchange boundary and syncs only in the new Room",
  async ({ browser, baseURL, first, second }) => {
    test.setTimeout(120_000);
    await saveSignalingUrl(first);
    await saveSignalingUrl(second);
    const oldCode = await startSync(first);
    await useCode(second, oldCode);
    await pair(first, second);
    await first.goto("/");
    await first.getByRole("button", { name: "New Log" }).click();
    await first.getByRole("button", { name: /Start from blank/ }).click();
    await first.getByLabel("Log Name").fill("Before restart");
    await first.getByRole("button", { name: "Create Blank Log" }).click();
    await expect(first.getByRole("heading", { name: "Before restart", exact: true })).toBeVisible();
    await first.goto("/settings");

    // Stall application frames on a real, authenticated peer channel until restart closes it.
    await first.addInitScript(() => {
      const send = RTCDataChannel.prototype.send;
      RTCDataChannel.prototype.send = new Proxy(send, {
        apply(target, channel: RTCDataChannel, args) {
          if (
            channel.label === "of/direct-peer/v1" &&
            typeof args[0] !== "string" &&
            !sessionStorage.getItem("stalled-exchange")
          ) {
            sessionStorage.setItem("stalled-exchange", "1");
            document.documentElement.setAttribute("data-stalled-exchange", "");
            channel.addEventListener(
              "close",
              () => {
                document.documentElement.setAttribute("data-stalled-exchange", "closed");
              },
              { once: true }
            );
            return;
          }
          return Reflect.apply(target, channel, args);
        },
      });
    });
    await first.reload();
    await expect(first.locator("html")).toHaveAttribute("data-stalled-exchange", "", {
      timeout: 30_000,
    });

    // Hold an independent reader lease to make the drain boundary observable.
    const tab = await first.context().newPage();
    await tab.goto("/settings");
    await tab.evaluate(
      () =>
        new Promise<void>((ready) => {
          void navigator.locks.request(
            "logger-room",
            { mode: "shared" },
            () =>
              new Promise<void>((release) => {
                window.addEventListener("release-test-exchange", () => release(), { once: true });
                ready();
              })
          );
        })
    );
    const dialog = first.getByRole("dialog", { name: "Start a new sync chain" });
    await openOptions(first, "Sync code and reset options");
    await first.getByRole("button", { name: "Start a new sync chain" }).click();
    const restart = dialog.getByRole("button", { name: "Start the new sync chain" });
    await restart.click();
    await expect(restart).toBeDisabled();
    await expect(first.getByLabel("Sync code")).toHaveValue(oldCode);
    await openOptions(tab, "Advanced connection settings");
    await tab.getByLabel("Signaling URL").fill(server);
    const save = tab.getByRole("button", { name: "Save signaling URL" });
    await save.click();
    await expect(save).toBeDisabled();
    await tab.evaluate(() => window.dispatchEvent(new Event("release-test-exchange")));
    await expect(dialog).toBeHidden();
    await expect(first.locator("html")).toHaveAttribute("data-stalled-exchange", "closed");
    const code = await first.getByLabel("Sync code").inputValue();
    expect(code).not.toBe(oldCode);
    await expect(tab.getByLabel("Sync code")).toHaveValue(code);
    await expect(
      tab.getByRole("alert").filter({ hasText: /Could not save signaling URL/ })
    ).toBeVisible();
    await tab.close();
    await expect(first.getByText("Device options", { exact: true })).toHaveCount(1);

    const context = await browser.newContext({ baseURL });
    try {
      const third = await context.newPage();
      await saveSignalingUrl(third);
      await useCode(third, code);
      await pair(first, third);
      await first.getByRole("link", { name: "All Logs" }).click();
      await expect(first.getByRole("link", { name: "Before restart", exact: true })).toBeVisible();
      await first.getByRole("button", { name: "New Log" }).click();
      await first.getByRole("button", { name: /Start from blank/ }).click();
      await first.getByLabel("Log Name").fill("After restart");
      await first.getByRole("button", { name: "Create Blank Log" }).click();
      await third.goto("/");
      await expect(third.getByRole("link", { name: "After restart", exact: true })).toBeVisible({
        timeout: 40_000,
      });
      await second.goto("/");
      await expect(second.getByRole("link", { name: "After restart", exact: true })).toHaveCount(0);
    } finally {
      await context.close();
    }
  }
);

devices(
  "direct Logger sync delivers image content to an approved device",
  async ({ first, second }) => {
    test.setTimeout(120_000);
    await saveSignalingUrl(first);
    await saveSignalingUrl(second);
    const code = await startSync(first);
    await useCode(second, code);
    await pair(first, second);

    await first.goto("/");
    await first.getByRole("button", { name: "New Log" }).click();
    await first.getByRole("button", { name: "Meals" }).click();
    await expect(first.getByRole("heading", { name: "Meals", exact: true })).toBeVisible();
    await first.getByRole("button", { name: "Add Entry" }).click();
    await first.getByLabel("Date & Time").fill("2026-06-15T12:30");
    await first.locator('[data-testid="image-file-input"]').setInputFiles({
      name: "meal.png",
      mimeType: "image/png",
      buffer: png,
    });
    await expect(first.getByRole("img", { name: "New attachment preview" })).toBeVisible();
    await first.getByLabel("Image caption").fill("Shared meal photo");
    await first.getByRole("button", { name: "Save Entry" }).click();
    await expect(first.getByRole("dialog")).toHaveCount(0);
    await expect(first.getByRole("img", { name: "Shared meal photo" })).toBeVisible();

    await second.goto("/");
    await expect(second.getByRole("link", { name: /Meals/ }).first()).toBeVisible({
      timeout: 40_000,
    });
    await second.getByRole("link", { name: /Meals/ }).first().click();
    await expect(second.getByRole("img", { name: "Shared meal photo" })).toBeVisible({
      timeout: 60_000,
    });
    await expect(second.getByText("Waiting for image sync")).toHaveCount(0);
    await expect(second.getByRole("status", { name: "Direct sync: Synced" })).toBeVisible({
      timeout: 60_000,
    });

    // Reconnect a Replica that still has the image after its removal on the first Device.
    const historyUrl = second.url();
    await second.goto("about:blank");
    await first.getByRole("img", { name: "Shared meal photo" }).click();
    await first.getByRole("dialog").getByRole("button", { name: "Delete", exact: true }).click();
    await first
      .getByRole("dialog")
      .getByRole("button", { name: "Delete entry", exact: true })
      .click();
    await expect(first.getByText("No Entries Yet", { exact: true })).toBeVisible();
    await second.goto(historyUrl);
    await expect(second.getByText("No Entries Yet", { exact: true })).toBeVisible({
      timeout: 60_000,
    });
    await expect(first.getByRole("img", { name: "Shared meal photo" })).toHaveCount(0);
  }
);
