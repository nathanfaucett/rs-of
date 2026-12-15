import { expect, type Page, test } from "@playwright/test";

const { DEVICES_SIGNAL_PORT = "4184" } = process.env;
const server = `ws://127.0.0.1:${DEVICES_SIGNAL_PORT}/v1/ws`;
const confirm = (page: Page) => page.getByRole("button", { name: "Confirm device", exact: true });

async function saveSignalingUrl(page: Page) {
  await page.goto("/settings");
  const input = page.getByLabel("Signaling URL");
  await expect(input).toBeVisible();
  await expect(input).toHaveValue("wss://unified.localhost:1355/signaling/v1/ws");
  await input.fill(server);
  await page.getByRole("button", { name: "Save signaling URL" }).click();
  await expect(page.getByText("Signaling URL saved")).toBeVisible();
}

/** One click: a new private sync code, direct sync on, and the code on screen. */
async function startSync(page: Page) {
  await page.goto("/settings");
  await page.getByRole("button", { name: "Create a new room" }).click();
  // Rewriting the sync scope opens the Logger state; a cold browser needs time for it.
  await expect(page.getByText("Direct sync is bound to this Room.")).toBeVisible({
    timeout: 20_000,
  });
  const code = await page.getByLabel("Sync code").inputValue();
  expect(code.split(" ")).toHaveLength(12);
  return code;
}

/** Joins the sync code that another device created. Direct sync switches on too. */
async function useCode(page: Page, code: string) {
  await page.goto("/settings");
  await page.getByRole("button", { name: "I have a sync code" }).click();
  await page.getByLabel("Sync code").fill(code);
  await page.getByRole("button", { name: "Join this room" }).click();
  await expect(page.getByText("Direct sync is bound to this Room.")).toBeVisible({
    timeout: 20_000,
  });
}

async function pair(first: Page, second: Page) {
  await first.goto("/settings");
  await first.getByRole("button", { name: "Create invitation" }).click();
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
  await expect(second.getByText("Waiting for the other device to approve")).toBeVisible();
  await expect(confirm(first)).toBeVisible();
  await expect(confirm(second)).toBeHidden();
  await confirm(first).click();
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

test("Devices shows the signaling URL first and reports invalid URLs in a popup", async ({
  page,
}) => {
  await page.goto("/settings");
  const devices = page.getByRole("region", { name: "Devices" });
  const input = devices.locator("form").first().getByLabel("Signaling URL");
  await expect(input).toBeVisible();
  await expect(devices.getByRole("button", { name: "Create a new room" })).toBeDisabled();
  await expect(devices.getByRole("button", { name: "I have a sync code" })).toBeDisabled();
  await expect(devices.getByText(/save a signaling URL/i)).toBeVisible();
  await input.fill("https://example.com/v1/ws");
  await devices.getByRole("button", { name: "Save signaling URL" }).click();
  const message = /Enter a secure signaling URL/;
  await expect(page.getByRole("alert").filter({ hasText: message })).toBeVisible();
  await expect(devices.getByText(message)).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Local Data" })).toHaveCount(0);
});

test("the sync code survives reload and a new sync chain replaces it", async ({ page }) => {
  await saveSignalingUrl(page);
  const oldCode = await startSync(page);
  await page.reload();
  await expect(page.getByText("Direct sync is bound to this Room.")).toBeVisible();
  await page.getByRole("button", { name: "Start a new sync chain" }).click();
  const dialog = page.getByRole("dialog", { name: "Start a new sync chain" });
  await expect(dialog.getByText(/leaves this Room and its approved devices/)).toBeVisible();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByText("Direct sync is bound to this Room.")).toBeVisible();
  await page.getByRole("button", { name: "Start a new sync chain" }).click();
  await dialog.getByRole("button", { name: "Start the new sync chain" }).click();
  const code = page.getByLabel("Sync code");
  await expect(code).not.toHaveValue(oldCode);
  await expect(code).not.toHaveValue("");
  const newCode = await code.inputValue();
  await page.reload();
  await expect(page.getByText("Direct sync is bound to this Room.")).toBeVisible();
  await expect(code).toHaveValue(newCode);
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
  await page.getByRole("button", { name: "Create invitation" }).click();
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
    await saveSignalingUrl(second);
    const code = await startSync(first);
    await useCode(second, code);
    await pair(first, second);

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
    await expect(second.getByText("Image content pending or unavailable")).toHaveCount(0);
  }
);
