import { expect, type Page, test } from "@playwright/test";

const publicKey = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
const password = "synthetic-direct-master";

async function createVault(page: Page, name: string) {
  await page.getByRole("button", { name: "Create new vault" }).click();
  await page.getByLabel("Vault name").fill(name);
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByLabel("Confirm password").fill(password);
  await page.getByRole("button", { name: "Create vault", exact: true }).click();
}

async function note(page: Page, name: string, body: string) {
  await page.getByRole("button", { name: "New item", exact: true }).click();
  await page.getByRole("menuitem", { name: "New secure note" }).click();
  await page.getByRole("textbox", { name: "Name", exact: true }).fill(name);
  await page.getByLabel("Notes", { exact: true }).fill(body);
  await page.getByRole("button", { name: "Create item" }).click();
  await expect(page.getByRole("button", { name, exact: true })).toBeVisible();
}

async function lock(page: Page) {
  await page.getByRole("button", { name: "Lock vault" }).click();
  await expect(page.getByRole("button", { name: "Create new vault" })).toBeVisible();
}

async function unlock(page: Page) {
  await page.getByRole("button", { name: /^Encrypted vault ID:/ }).click();
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByRole("button", { name: "Unlock", exact: true }).click();
}

async function importInvitation(page: Page, invitation: string) {
  await page.getByLabel("Peer invitation").fill(invitation);
  await page.getByRole("button", { name: "Inspect invitation" }).click();
  await expect(page.getByText(/^Peer: /)).toBeVisible();
}

async function pair(firstPage: Page, secondPage: Page, beforeSecondApproval?: () => Promise<void>) {
  await firstPage.getByRole("button", { name: "Create invitation" }).click({ timeout: 5000 });
  const first = firstPage.getByLabel("Your invitation");
  await expect(first).not.toHaveValue("");
  await importInvitation(secondPage, await first.inputValue());
  const second = secondPage.getByLabel("Your invitation");
  await expect(second).not.toHaveValue("");
  await importInvitation(firstPage, await second.inputValue());
  await firstPage.getByRole("button", { name: "Approve peer and start" }).click();
  await expect(firstPage.getByText("Waiting for mutual approval", { exact: true })).toBeVisible();
  await beforeSecondApproval?.();
  await secondPage.getByRole("button", { name: "Approve peer and start" }).click();
}

test("signed-out peers restore and merge encrypted vaults while locked", async ({
  browser,
  page,
}) => {
  test.setTimeout(150_000);
  const other = await browser.newContext();
  const peer = await other.newPage();
  const signaling: string[] = [];
  for (const tab of [page, peer]) {
    tab.on("request", (request) => {
      if (new URL(request.url()).pathname.startsWith("/chain-rendezvous/")) {
        signaling.push(request.postData() ?? "");
      }
    });
    await tab.addInitScript(() => {
      const send = RTCDataChannel.prototype.send;
      let payloads = 0;
      let plaintext = false;
      Reflect.set(window, "directTraffic", () => ({ payloads, plaintext }));
      RTCDataChannel.prototype.send = new Proxy(send, {
        apply(target, channel: RTCDataChannel, [data]) {
          if (channel.label === "of-chain") {
            payloads++;
            const text = typeof data === "string" ? data : new TextDecoder().decode(data);
            if (/synthetic-(?:direct-master|[a-z]+-secret)/.test(text)) plaintext = true;
          }
          return Reflect.apply(target, channel, [data]);
        },
      });
    });
  }
  try {
    await Promise.all([page.goto("/"), peer.goto("/")]);
    await createVault(page, "Direct vault");
    await note(page, "Original note", "synthetic-original-secret");
    await lock(page);
    await pair(page, peer, async () => {
      await expect(peer.getByRole("button", { name: /^Encrypted vault ID:/ })).toHaveCount(0);
    });
    await expect(peer.getByRole("button", { name: /^Encrypted vault ID:/ })).toBeVisible({
      timeout: 45_000,
    });
    await Promise.all(
      [page, peer].map(async (tab) => {
        await expect(tab.getByText("Direct sync complete", { exact: true })).toBeVisible();
      })
    );
    // Publishing received history must not schedule another offer.
    await Promise.all(
      [page, peer].map((tab) =>
        expect(
          tab.waitForRequest(
            (request) =>
              new URL(request.url()).pathname.startsWith("/chain-rendezvous/") &&
              (request.postData() ?? "").includes('"kind":"offer"'),
            { timeout: 2000 }
          )
        ).rejects.toThrow("Timeout")
      )
    );
    await unlock(peer);
    await peer.getByRole("button", { name: "Original note", exact: true }).click();
    await peer.getByRole("button", { name: "Show Notes", exact: true }).click();
    await expect(peer.getByText("synthetic-original-secret", { exact: true })).toBeVisible();

    await Promise.all([page.context().setOffline(true), other.setOffline(true)]);
    await unlock(page);
    await note(page, "First offline note", "synthetic-first-secret");
    const original = page.getByRole("button", { name: "Original note", exact: true });
    await page
      .getByRole("listitem")
      .filter({ has: original })
      .getByRole("button", { name: "Delete", exact: true })
      .click();
    await page.getByRole("button", { name: "Confirm delete", exact: true }).click();
    await note(peer, "Second offline note", "synthetic-second-secret");
    await Promise.all([lock(page), lock(peer)]);
    await Promise.all([page.context().setOffline(false), other.setOffline(false)]);
    await Promise.all(
      [page, peer].map(async (tab) => {
        await expect(tab.getByText("Direct sync complete", { exact: true })).toBeVisible({
          timeout: 55_000,
        });
        await unlock(tab);
        await expect(
          tab.getByRole("button", { name: "First offline note", exact: true })
        ).toBeVisible();
        await expect(
          tab.getByRole("button", { name: "Second offline note", exact: true })
        ).toBeVisible();
        await expect(tab.getByRole("button", { name: "Original note", exact: true })).toHaveCount(
          0
        );
        const traffic = await tab.evaluate(() => Reflect.get(window, "directTraffic")());
        expect(traffic.payloads).toBeGreaterThan(0);
        expect(traffic.plaintext).toBe(false);
      })
    );
    expect(signaling.length).toBeGreaterThan(0);
    expect(signaling.join(" ")).not.toMatch(/synthetic-|Direct vault|Original note/);
    await lock(page);
    await page.getByRole("button", { name: "Revoke peer and stop" }).click();
    await expect(page.getByRole("button", { name: "Create invitation" })).toBeVisible();
    await expect(page.getByText("Direct sync stopped", { exact: true })).toBeVisible();
    await unlock(page);
    await expect(
      page.getByRole("button", { name: "Second offline note", exact: true })
    ).toBeVisible();
  } finally {
    await other.close();
  }
});

test("independently created vault histories merge through the locked selector", async ({
  browser,
  page,
}) => {
  test.setTimeout(90_000);
  const context = await browser.newContext();
  const other = await context.newPage();
  try {
    const tabs = [page, other];
    await Promise.all(
      tabs.map(async (tab, index) => {
        await tab.goto("/");
        await createVault(tab, `Independent ${index}`);
        await note(tab, `Independent note ${index}`, `Encrypted ${index}`);
        await lock(tab);
      })
    );
    const selectors = tabs.map((tab) => tab.getByRole("button", { name: /^Encrypted vault ID:/ }));
    const ids = await Promise.all(
      selectors.map(async (selector) => (await selector.innerText()).split("ID: ")[1])
    );
    expect(ids[0]).not.toBe(ids[1]);
    await pair(page, other);
    await Promise.all(
      selectors.map(async (selector) => {
        await expect(selector).toHaveCount(2, { timeout: 45_000 });
        for (const id of ids)
          await expect(selector.filter({ hasText: `ID: ${id}` })).toHaveCount(1);
      })
    );
  } finally {
    await context.close();
  }
});

test("approved sync retries promptly without a peer presence hint", async ({ browser, page }) => {
  const context = await browser.newContext();
  try {
    const other = await context.newPage();
    await Promise.all([page.goto("/"), other.goto("/")]);
    await page.getByRole("button", { name: "Create invitation" }).click();
    const invitation = (tab: Page) => tab.getByLabel("Your invitation").inputValue();
    const first = await invitation(page);
    await importInvitation(other, first);
    const second = await invitation(other);
    await importInvitation(page, second);
    const offerer = first < second ? page : other;

    let attempts = 0;
    const release = Promise.withResolvers<void>();
    await offerer.route("**/chain-rendezvous/**", async (route) => {
      attempts++;
      if (attempts === 5) await release.promise;
      await route.abort();
    });
    const waiting = offerer.getByText("Waiting for mutual approval", { exact: true });
    expect(attempts).toBe(0);
    await offerer.getByRole("button", { name: "Approve peer and start" }).click();
    await expect(waiting).toBeVisible();
    expect(attempts).toBe(1);

    await offerer.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect.poll(() => attempts, { timeout: 5000 }).toBe(2);
    await expect(waiting).toBeVisible();

    await createVault(offerer, "Local commit schedules sync");
    await expect.poll(() => attempts, { timeout: 5000 }).toBe(3);
    await lock(offerer);
    await expect(waiting).toBeVisible();

    await offerer.evaluate(() => window.dispatchEvent(new Event("pageshow")));
    await expect.poll(() => attempts, { timeout: 5000 }).toBe(4);
    await expect(waiting).toBeVisible();

    await offerer.getByRole("button", { name: "Sync now" }).click({ timeout: 3000 });
    try {
      await expect.poll(() => attempts, { timeout: 5000 }).toBe(5);
      await offerer.evaluate(() => {
        window.dispatchEvent(new Event("focus"));
        window.dispatchEvent(new Event("pageshow"));
      });
      expect(attempts).toBe(5);
    } finally {
      release.resolve();
    }
    await expect.poll(() => attempts, { timeout: 5000 }).toBe(6);
    await expect(waiting).toBeVisible();

    await offerer.getByRole("button", { name: "Revoke peer and stop" }).click();
    await expect(offerer.getByText("Direct sync stopped", { exact: true })).toBeVisible();
    await expect(offerer.getByRole("button", { name: "Sync now" })).toHaveCount(0);
    await offerer.evaluate(() => window.dispatchEvent(new Event("focus")));
    await createVault(offerer, "Local commit after stop");
    await expect(offerer.getByRole("button", { name: "Lock vault" })).toBeVisible();
    expect(attempts).toBe(6);
  } finally {
    await context.close();
  }
});

test("a local vault keeps its first Chain after revocation and reload", async ({ page }) => {
  await page.goto("/");
  await createVault(page, "Scoped vault");
  await lock(page);
  const remote = (chain: string) => `of-vault-sync-1:${chain}:${publicKey}`;
  await importInvitation(page, remote("01890f4e-7c00-4000-8000-000000000001"));
  await page.getByRole("button", { name: "Approve peer and start" }).click();
  await page.getByRole("button", { name: "Revoke peer and stop" }).click();
  await expect(page.getByRole("button", { name: "Create invitation" })).toBeVisible();
  await page.reload();
  await importInvitation(page, remote("01890f4e-7c00-4000-8000-000000000002"));
  await page.getByRole("button", { name: "Approve peer and start" }).click();
  await expect(page.getByRole("alert")).toContainText("already bound to a different sync scope");
  await unlock(page);
  await expect(page.getByRole("button", { name: "New item", exact: true })).toBeVisible();
});

test("failed revocation releases the trust lock and can be retried", async ({ page }) => {
  const chain = "01890f4e-7c00-4000-8000-000000000003";
  await page.goto("/");
  await importInvitation(page, `of-vault-sync-1:${chain}:${publicKey}`);
  await page.getByRole("button", { name: "Approve peer and start" }).click();
  await expect(page.getByText("Waiting for mutual approval", { exact: true })).toBeVisible();
  await page.evaluate(() => {
    const put = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (...args) {
      if (this.name === "local-trust") {
        IDBObjectStore.prototype.put = put;
        throw new Error("Injected ACL write failure");
      }
      return Reflect.apply(put, this, args);
    };
  });
  await page.getByRole("button", { name: "Revoke peer and stop" }).click();
  await expect(page.getByRole("alert")).toContainText("revocation is pending");
  await expect
    .poll(() =>
      page.evaluate(async (id) => {
        const { held } = await navigator.locks.query();
        return held?.some(({ name }) => name === `of-chain-trust:password-manager:${id}`);
      }, chain)
    )
    .toBe(false);
  await page.getByRole("button", { name: "Retry revocation" }).click();
  await expect(page.getByRole("button", { name: "Create invitation" })).toBeVisible();
  await expect(page.getByText("Direct sync stopped", { exact: true })).toBeVisible();
});
