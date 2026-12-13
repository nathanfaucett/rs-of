import { expect, type Page, test } from "@playwright/test";

const { DEVICES_SIGNAL_PORT = "4182" } = process.env;
const server = `ws://127.0.0.1:${DEVICES_SIGNAL_PORT}/v1/ws`;
const confirm = (page: Page) => page.getByRole("button", { name: "Confirm device" });
const reject = (page: Page) => page.getByRole("button", { name: "Reject device" });
const empty = (page: Page) => page.getByText("No approved devices");
const key = (page: Page) => page.getByLabel("This device’s public key").inputValue();

async function settings(page: Page) {
  await page.goto("/settings");
  const input = page.getByLabel("Signaling URL");
  await expect(input).toHaveValue("wss://unified.localhost:1355/signaling/v1/ws");
  await input.fill(server);
  await page.getByRole("button", { name: "Save signaling URL" }).click();
  await expect(page.getByText("Signaling URL saved")).toBeVisible();
}

async function invite(page: Page) {
  await page.getByRole("button", { name: "Create invitation" }).click();
  await expect(page.getByRole("img", { name: "Pairing QR code" })).toBeVisible();
  return page.getByLabel("Invitation link").inputValue();
}

async function request(first: Page, second: Page, link: string) {
  await second.goto(link);
  await expect(second.getByText("Waiting for the inviting device")).toBeVisible();
  await expect(confirm(first)).toBeVisible();
  await expect(second).toHaveURL(/\/settings\/?$/);
}

function observeRooms(page: Page) {
  const sockets: { joined: string; closed: boolean; sent: string[] }[] = [];
  page.on("websocket", (socket) => {
    if (socket.url() !== server) return;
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

test("two tabs in the same browser profile cannot pair as different devices", async ({ page }) => {
  await settings(page);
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

devices(
  "one invitation requires two local confirmations and survives reopening",
  async ({ first, second }) => {
    const socketsA = observeRooms(first);
    const socketsB = observeRooms(second);
    await settings(first);
    await settings(second);
    const aKey = await key(first);
    const bKey = await key(second);
    expect(aKey).not.toBe(bKey);
    const link = await invite(first);
    const room = new URL(link).hash.slice("#of-pair-v1=".length).split(".")[0];
    expect(socketsA.map(({ joined }) => joined)).toEqual([room]);
    await request(first, second, link);
    expect(socketsB.map(({ joined }) => joined)).toEqual([room]);
    expect(socketsB[0]?.sent).toEqual(["request"]);
    await expect(empty(first)).toBeVisible();
    await expect(empty(second)).toBeVisible();
    await first.getByLabel("Device label").fill("Second browser");
    await confirm(first).click();
    await expect(first.getByText("Second browser", { exact: true })).toBeVisible();
    await expect(confirm(second)).toBeVisible();
    await expect(empty(second)).toBeVisible();
    await confirm(second).click();
    await expect(first.getByText("Pairing complete")).toBeVisible();
    await expect(
      second.getByText("Device approved on this device. Delivery not confirmed.")
    ).toBeVisible();
    await expect.poll(() => [...socketsA, ...socketsB].every(({ closed }) => closed)).toBe(true);
    expect(socketsA[0]?.sent).toEqual(["accept"]);
    expect(socketsB[0]?.sent).toEqual(["request", "finish"]);
    for (const page of [first, second]) {
      expect(await page.evaluate(() => Reflect.get(window, "pairingTest").rtc)).toBe(0);
      await page.goto("/");
      await expect(page.getByRole("button", { name: "Create new vault" })).toBeVisible();
      await expect(page.getByText("Existing vaults")).toBeHidden();
    }
    const reopened = await second.context().newPage();
    await second.close();
    await reopened.goto("/settings");
    expect(await key(reopened)).toBe(bKey);
    await expect(reopened.getByText("Unnamed device", { exact: true })).toBeVisible();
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
        if (this.name === "ofsdk-peer-store" && tx.mode === "readwrite") {
          IDBDatabase.prototype.transaction = transaction;
          queueMicrotask(() => tx.abort());
        }
        return tx;
      };
    });
    await first.getByRole("button", { name: "Remove device" }).click();
    await expect(empty(localTab)).toBeVisible();
    await expect(first.getByText(/Device is blocked here/i)).toBeVisible();
    await first.getByRole("button", { name: "Retry removal" }).click();
    await expect(first.getByText(/Device is blocked here/i)).toBeHidden();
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
    const rejected = await invite(first);
    await request(first, second, rejected);
    await reject(first).click();
    await expect(second.getByText("Pairing rejected")).toBeVisible();
    await expect(empty(first)).toBeVisible();
    await expect(empty(second)).toBeVisible();

    const canceled = await invite(first);
    expect(canceled).not.toBe(rejected);
    await request(first, second, canceled);
    await second.getByRole("button", { name: "Cancel pairing" }).click();
    await expect(first.getByText("Pairing incomplete", { exact: false })).toBeVisible();
    await expect(empty(first)).toBeVisible();
    await expect(empty(second)).toBeVisible();

    await first.clock.install();
    const expired = await invite(first);
    await first.clock.fastForward(5 * 60_000);
    await expect(first.getByText("Pairing expired", { exact: false })).toBeVisible();
    await second.goto(expired);
    await expect(second.getByText("Invitation is no longer available")).toBeVisible();
    await expect(empty(first)).toBeVisible();
    await expect(empty(second)).toBeVisible();

    await request(first, second, await invite(first));
    await confirm(first).click();
    await reject(second).click();
    await expect(first.getByText("Pairing rejected")).toBeVisible();
    await expect(first.getByText("Unnamed device", { exact: true })).toBeVisible();
    await expect(empty(second)).toBeVisible();
  }
);

devices(
  "Room discovery does not grant approval; pasted approval stays when a peer leaves",
  async ({ first, second }) => {
    await settings(first);
    await settings(second);
    await first.getByRole("button", { name: "Generate Room phrase" }).click();
    const phrase = await first.getByLabel("Room phrase").inputValue();
    expect(phrase.split(" ")).toHaveLength(12);
    await first.getByRole("button", { name: "Select Room" }).click();
    await second.getByLabel("Room phrase").fill(`  ${phrase.toUpperCase()}  `);
    await second.getByRole("button", { name: "Select Room" }).click();
    await expect(first.getByText("Room selected on this device")).toBeVisible();
    await expect(second.getByText("Room selected on this device")).toBeVisible();
    await expect(empty(first)).toBeVisible();
    await first.getByLabel("Paste public key").fill(await key(second));
    await first.getByRole("button", { name: "Review key" }).click();
    await expect(empty(first)).toBeVisible();
    await confirm(first).click();
    await expect(first.getByText("Seen in Room (unverified)")).toBeVisible();
    await expect(empty(second)).toBeVisible();
    await second.close();
    await expect(first.getByText("Not seen in Room")).toBeVisible();
    await expect(first.getByText("Unnamed device", { exact: true })).toBeVisible();
  }
);

devices("a lost acknowledgment never lets the requester confirm", async ({ first, second }) => {
  await first.routeWebSocket(server, (client) => {
    const endpoint = client.connectToServer();
    client.onMessage((message) => {
      if (JSON.parse(String(message)).payload?.kind !== "accept") endpoint.send(message);
    });
  });
  await settings(first);
  await settings(second);
  await request(first, second, await invite(first));
  await confirm(first).click();
  await expect(first.getByText("Waiting for the other device to confirm")).toBeVisible();
  await expect(first.getByText("Unnamed device", { exact: true })).toBeVisible();
  await expect(second.getByText("Waiting for the inviting device")).toBeVisible();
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
    const link = await invite(first);
    const [room, target] = new URL(link).hash.slice("#of-pair-v1=".length).split(".");
    const publicKey = await key(second);
    const response = await second.evaluate(
      async ({ server, room, target, publicKey }) => {
        async function send(roomId: string | undefined) {
          const socket = new WebSocket(server);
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
        return [await send("0".repeat(64)), await send(room)];
      },
      { server, room, target, publicKey }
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
    await expect(second.getByText("Waiting for the inviting device")).toBeVisible();
    await expect(empty(first)).toBeVisible();
    await expect(empty(second)).toBeVisible();
    await confirm(first).click();
    await confirm(second).click();
    await expect(first.getByText("Pairing complete")).toBeVisible();
  }
);

async function openVault(page: Page, name: string, password: string) {
  await page.goto("/");
  await page.getByRole("button", { name, exact: true }).click();
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByRole("button", { name: "Unlock", exact: true }).click();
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
    await first.getByRole("button", { name: "Create new vault" }).click();
    await first.getByLabel("Vault name").fill("Direct vault");
    await first.getByLabel("Master password", { exact: true }).fill(password);
    await first.getByLabel("Confirm password").fill(password);
    await first.getByRole("button", { name: "Create vault", exact: true }).click();
    await addNote(first, "Original note");
    // The lock control lives in the navigation sidebar, outside the route navigation.
    await first.getByRole("button", { name: "Lock vault", exact: true }).click();
    await expect(first.getByRole("button", { name: "Direct vault", exact: true })).toBeVisible();
    const roomSockets = [observeRooms(first), observeRooms(second)];
    await settings(first);
    await settings(second);
    await request(first, second, await invite(first));
    await confirm(first).click();
    await confirm(second).click();
    await expect(first.getByText("Pairing complete")).toBeVisible();
    await first.getByRole("button", { name: "Generate Room phrase" }).click();
    const phrase = await first.getByLabel("Room phrase").inputValue();
    await second.getByLabel("Room phrase").fill(phrase);
    for (const page of [first, second]) {
      await page.getByRole("button", { name: "Select Room" }).click();
      await expect(page.getByText("Room selected on this device")).toBeVisible();
      await expect(page.getByRole("button", { name: "Sync vault" })).toBeHidden();
      await page.getByRole("button", { name: "Allow direct vault sync" }).click();
      await expect(page.getByText("Direct vault sync is bound to this Room.")).toBeVisible();
    }
    await expect
      .poll(() =>
        roomSockets.map(
          (sockets) => sockets.filter((socket) => socket.joined && !socket.closed).length
        )
      )
      .toEqual([1, 1]);
    await expect(second.getByRole("button", { name: "Lock vault" })).toBeHidden();
    await second.getByRole("button", { name: "Sync vault" }).click();
    await expect(second.getByText("Direct vault sync complete")).toBeVisible({ timeout: 40_000 });
    await expect(first.getByText("Direct vault sync complete")).toBeVisible();
    await openVault(second, "Direct vault", password);
    await second.getByRole("button", { name: "Original note", exact: true }).click();
    await second.getByRole("button", { name: "Show Notes" }).click();
    await expect(second.getByText("Private note: Original note", { exact: true })).toBeVisible();

    await openVault(first, "Direct vault", password);
    // Keep the real signaling path, but hide the roster's unverified presence hint.
    await first.routeWebSocket(server, (client) => {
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
      await expect(page.getByText("Direct vault sync is bound to this Room.")).toBeVisible();
      await expect(page.getByRole("button", { name: "Select Room" })).toBeDisabled();
    }
    await expect(first.getByText("Not seen in Room")).toBeVisible();
    await first.getByRole("button", { name: "Sync vault" }).click();
    await expect(first.getByText("Direct vault sync complete")).toBeVisible({ timeout: 40_000 });
    await expect(second.getByText("Direct vault sync complete")).toBeVisible();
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
  }
);

devices(
  "Room consent survives restart and precludes Storage sign-in or Room changes",
  async ({ first }) => {
    await settings(first);
    await first.getByRole("button", { name: "Generate Room phrase" }).click();
    await first.getByRole("button", { name: "Select Room" }).click();
    await expect(first.getByText("Room selected on this device")).toBeVisible();
    await first.getByRole("button", { name: "Allow direct vault sync" }).click();
    await expect(first.getByText("Direct vault sync is bound to this Room.")).toBeVisible();
    await first.reload();
    await expect(first.getByText("Direct vault sync is bound to this Room.")).toBeVisible();
    await expect(first.getByRole("button", { name: "Select Room" })).toBeDisabled();
    await first.addInitScript(() => {
      const exportKey = SubtleCrypto.prototype.exportKey;
      SubtleCrypto.prototype.exportKey = function (
        this: SubtleCrypto,
        format: KeyFormat,
        key: CryptoKey
      ) {
        if (key.algorithm.name === "Ed25519") return Promise.reject(new Error("Key unavailable"));
        return Reflect.apply(exportKey, this, [format, key]);
      } as typeof exportKey;
    });
    await first.goto("/login");
    await expect(first.getByRole("link", { name: "Open Device settings" })).toBeVisible();
    await expect(first.getByRole("button", { name: "Sign in with IdP" })).toBeHidden();
  }
);

devices(
  "a retained vault without provenance stays local and cannot bind to a Room",
  async ({ first }) => {
    await first.goto("/");
    await first.getByRole("button", { name: "Create new vault" }).click();
    await first.getByLabel("Vault name").fill("Retained vault");
    await first.getByLabel("Master password", { exact: true }).fill("retained vault password");
    await first.getByLabel("Confirm password").fill("retained vault password");
    await first.getByRole("button", { name: "Create vault", exact: true }).click();
    await expect(first.getByRole("button", { name: "New item" })).toBeVisible();
    // Model a pre-feature profile: retain SQL history but omit the new provenance record.
    await first.evaluate(
      () =>
        new Promise<void>((resolve, reject) => {
          const request = indexedDB.open("password-manager-devices", 1);
          request.onerror = () => reject(request.error);
          request.onsuccess = () => {
            const db = request.result;
            const tx = db.transaction("local", "readwrite");
            tx.objectStore("local").delete("vaultKnownPristine");
            tx.oncomplete = () => {
              db.close();
              resolve();
            };
            tx.onabort = () => {
              db.close();
              reject(tx.error);
            };
          };
        })
    );
    await settings(first);
    await first.getByRole("button", { name: "Generate Room phrase" }).click();
    await first.getByRole("button", { name: "Select Room" }).click();
    await first.getByRole("button", { name: "Allow direct vault sync" }).click();
    await expect(first.getByText(/This vault has unknown sync history/)).toBeVisible();
    await openVault(first, "Retained vault", "retained vault password");
    await first.goto("/");
    await expect(first.getByRole("link", { name: "Sign in to sync" })).toBeVisible();
  }
);
