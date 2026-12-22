import { expect, type Signaling, test } from "./test.js";

const roomId = "12".repeat(32);
const scope = { protocol: "demo", kind: "sql", store: roomId, version: 1 };
type Reconnect = { initialDelayMs?: number; maxDelayMs?: number };

async function openPeerPage(
  browser: import("@playwright/test").Browser,
  signaling: Signaling,
) {
  const page = await browser.newPage();
  await page.goto("/packages/sdk/browser-tests/index.html");
  await page.waitForFunction(() => "peer" in window);
  const publicKey = await page.evaluate(async (url) => {
    const { hex, SignalingRoom } = window.peer;
    const pair = await crypto.subtle.generateKey("Ed25519", false, [
      "sign",
      "verify",
    ]);
    const publicKey = hex(
      new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey)),
    );
    window.identity = {
      publicKey,
      sign: async (bytes: Uint8Array) =>
        new Uint8Array(
          await crypto.subtle.sign("Ed25519", pair.privateKey, bytes),
        ),
    };
    window.signalingUrl = url;
    const RTC = window.RTCPeerConnection;
    window.starts = 0;
    window.RTCPeerConnection = class extends RTC {
      constructor(...args: ConstructorParameters<typeof RTCPeerConnection>) {
        super(...args);
        window.starts++;
      }
    };
    window.sent = [];
    const send = SignalingRoom.prototype.send;
    SignalingRoom.prototype.send = function (to: string, payload: unknown) {
      const type = (payload as { body: unknown[] }).body[0];
      window.sent.push({ to, type });
      if (type === window.hold) {
        window.held = () => send.call(this, to, payload);
        return;
      }
      return send.call(this, to, payload);
    };
    return publicKey;
  }, signaling.url);
  return { page, publicKey };
}

async function startSession(
  page: import("@playwright/test").Page,
  peerKey: string,
  reconnect?: Reconnect,
) {
  await page.evaluate(
    async ({ peerKey, roomId, scope, reconnect }) => {
      const { PeerApprovals, startDirectSyncSession } = window.peer;
      window.approvals = new PeerApprovals(window.identity.publicKey, [
        peerKey,
      ]);
      window.statuses = [];
      window.watched = [];
      window.transports = [];
      window.session = startDirectSyncSession({
        signalingUrl: window.signalingUrl,
        roomId,
        identity: window.identity,
        approvals: window.approvals,
        scope,
        onTransport: (transport, peer) => {
          window.transports.push({ peer, role: transport.role, transport });
        },
        onStatus: (status) => {
          window.statuses.push(status);
          window.syncStatus = status;
        },
        ...(reconnect === undefined ? {} : { reconnect }),
      });
    },
    { peerKey, roomId, scope, reconnect },
  );
}

async function hold(
  page: import("@playwright/test").Page,
  type: string | undefined,
) {
  await page.evaluate((type) => {
    window.hold = type;
    window.held = undefined;
  }, type);
}

test("hands each approved peer a live transport; the lower public key opens", async ({
  browser,
  signaling,
}) => {
  const a = await openPeerPage(browser, signaling);
  const b = await openPeerPage(browser, signaling);
  await startSession(a.page, b.publicKey);
  await startSession(b.page, a.publicKey);
  await expect
    .poll(() => a.page.evaluate(() => window.transports.length))
    .toBe(1);
  await expect
    .poll(() => b.page.evaluate(() => window.transports.length))
    .toBe(1);
  const handed = await Promise.all(
    [a, b].map(({ page }) =>
      page.evaluate(() => ({
        peer: window.transports[0]?.peer,
        role: window.transports[0]?.role,
      })),
    ),
  );
  expect(handed.map((entry) => entry.peer)).toEqual([b.publicKey, a.publicKey]);
  // The lower key is the offerer; the higher key listens and answers.
  const [opener, responder] = a.publicKey < b.publicKey ? [a, b] : [b, a];
  expect(await opener.page.evaluate(() => window.transports[0]?.role)).toBe(
    "initiator",
  );
  expect(await responder.page.evaluate(() => window.transports[0]?.role)).toBe(
    "responder",
  );
  await opener.page.evaluate(() =>
    window.transports[0].transport.send(new TextEncoder().encode("ping")),
  );
  expect(
    await responder.page.evaluate(async () =>
      new TextDecoder().decode(await window.transports[0].transport.receive()),
    ),
  ).toBe("ping");
  for (const { page } of [a, b]) {
    await expect
      .poll(() => page.evaluate(() => window.syncStatus?.peers?.[0]?.attempt))
      .toBe("live");
    await expect
      .poll(() => page.evaluate(() => window.syncStatus?.peers[0]?.presence))
      .toBe("recent");
  }
  const seen = await a.page.evaluate(() =>
    window.statuses.map((status) => status.state),
  );
  expect(seen.slice(0, 1)).toEqual(["joining"]);
  expect(seen.at(-1)).toBe("joined");
  a.page.evaluate(() => window.session.stop());
  await expect
    .poll(() => a.page.evaluate(() => window.syncStatus?.state))
    .toBe("stopped");
  expect(
    await a.page.evaluate(() => {
      const watched: string[] = [];
      const unwatch = window.session.watch((status) =>
        watched.push(status.state),
      );
      unwatch();
      return [watched, window.transports[0].transport.closed.aborted];
    }),
  ).toEqual([["stopped"], true]);
  await expect
    .poll(() =>
      b.page.evaluate(() => window.transports[0].transport.closed.aborted),
    )
    .toBe(true);
});

test("rejoins the Room with backoff after room loss", async ({
  browser,
  signaling,
}) => {
  const page = await openPeerPage(browser, signaling);
  await startSession(page.page, "aa".repeat(32), {
    initialDelayMs: 150,
    maxDelayMs: 600,
  });
  await expect
    .poll(() => page.page.evaluate(() => window.syncStatus?.state))
    .toBe("joined");
  await signaling.kill();
  await expect
    .poll(() => page.page.evaluate(() => window.syncStatus?.state))
    .toBe("joining");
  await signaling.restart();
  await expect
    .poll(() => page.page.evaluate(() => window.syncStatus?.state), {
      timeout: 15000,
    })
    .toBe("joined");
});

test("wakes on online events after room loss", async ({
  browser,
  signaling,
}) => {
  const page = await openPeerPage(browser, signaling);
  await startSession(page.page, "aa".repeat(32), {
    initialDelayMs: 60_000,
    maxDelayMs: 60_000,
  });
  await expect
    .poll(() => page.page.evaluate(() => window.syncStatus?.state))
    .toBe("joined");
  await signaling.kill();
  await expect
    .poll(() => page.page.evaluate(() => window.syncStatus?.state))
    .toBe("joining");
  await signaling.restart();
  await page.page.evaluate(() => window.dispatchEvent(new Event("online")));
  // A backoff retry alone would wait the configured 60 seconds.
  await expect
    .poll(() => page.page.evaluate(() => window.syncStatus?.state), {
      timeout: 10000,
    })
    .toBe("joined");
});

test("reports the signaling server as unreachable when no server answers", async ({
  browser,
}) => {
  const { page } = await openPeerPage(browser, {
    url: "ws://127.0.0.1:9",
    kill: async () => {},
    restart: async () => {},
  });
  // A long backoff keeps the reported state stable, because nothing ever answers.
  await startSession(page, "aa".repeat(32), {
    initialDelayMs: 60_000,
    maxDelayMs: 60_000,
  });
  await expect
    .poll(() => page.evaluate(() => window.syncStatus?.signaling))
    .toBe("unreachable");
  await expect
    .poll(() => page.evaluate(() => window.syncStatus?.state))
    .toBe("joining");
});

test("runs at most one attempt per approved peer", async ({
  browser,
  signaling,
}) => {
  const a = await openPeerPage(browser, signaling);
  const b = await openPeerPage(browser, signaling);
  const responder = a.publicKey < b.publicKey ? b : a;
  const opener = a.publicKey < b.publicKey ? a : b;
  await hold(responder.page, "accept");
  await startSession(a.page, b.publicKey);
  await startSession(b.page, a.publicKey);
  await expect
    .poll(() =>
      opener.page.evaluate(() => window.sent.some((s) => s.type === "connect")),
    )
    .toBe(true);
  // Wakeups and unrelated approval changes must not start a second attempt.
  for (let i = 0; i < 3; i++) {
    await opener.page.evaluate(() => window.dispatchEvent(new Event("online")));
  }
  await opener.page.evaluate(async () => {
    // A lower key makes this peer a listener, so its own attempt cannot send a connect.
    const unrelated = "00".repeat(32);
    await window.approvals.add(unrelated);
    await window.approvals.remove(unrelated);
    await new Promise((done) => setTimeout(done, 300));
  });
  expect(
    await opener.page.evaluate(() => ({
      connects: window.sent.filter((s) => s.type === "connect").length,
      starts: window.starts,
      attempt: window.syncStatus?.peers[0]?.attempt,
    })),
  ).toEqual({ connects: 1, starts: 0, attempt: "opening" });
  await responder.page.evaluate(() => window.held?.());
  await expect
    .poll(() => opener.page.evaluate(() => window.transports.length))
    .toBe(1);
  await expect
    .poll(() => responder.page.evaluate(() => window.transports.length))
    .toBe(1);
  for (const { page } of [opener, responder]) {
    expect(await page.evaluate(() => window.starts)).toBe(1);
  }
});

test("cancels an obsolete open on room loss; late results are closed, not handed over", async ({
  browser,
  signaling,
}) => {
  const a = await openPeerPage(browser, signaling);
  const b = await openPeerPage(browser, signaling);
  const responder = a.publicKey < b.publicKey ? b : a;
  const opener = a.publicKey < b.publicKey ? a : b;
  await hold(responder.page, "accept");
  await startSession(a.page, b.publicKey);
  await startSession(b.page, a.publicKey);
  await expect
    .poll(() =>
      opener.page.evaluate(() => window.sent.some((s) => s.type === "connect")),
    )
    .toBe(true);
  await signaling.kill();
  for (const { page } of [a, b]) {
    await expect
      .poll(() =>
        page.evaluate(() => [
          window.syncStatus?.state,
          window.transports.length,
          window.starts,
        ]),
      )
      .toEqual(["joining", 0, 0]);
  }
  // The held acceptance belongs to the obsolete attempt and must not create a transport.
  await responder.page.evaluate(() => {
    try {
      window.held?.();
    } catch {
      // The Room is gone; the stale send cannot reach anyone.
    }
  });
  await opener.page.evaluate(async () => {
    await new Promise((done) => setTimeout(done, 300));
  });
  expect(
    await opener.page.evaluate(() => ({
      transports: window.transports.length,
      starts: window.starts,
    })),
  ).toEqual({ transports: 0, starts: 0 });
  // A fresh attempt on the new Room must complete; stale holds are cleared first.
  await hold(responder.page, undefined);
  await signaling.restart();
  await expect
    .poll(() => opener.page.evaluate(() => window.syncStatus?.state))
    .toBe("joined");
  await expect
    .poll(() => opener.page.evaluate(() => window.transports.length))
    .toBe(1);
  await expect
    .poll(() => responder.page.evaluate(() => window.transports.length))
    .toBe(1);
  for (const { page } of [a, b]) {
    expect(await page.evaluate(() => window.starts)).toBe(1);
  }
});

test("approval removal cancels a pending open without waiting for the peer", async ({
  browser,
  signaling,
}) => {
  const a = await openPeerPage(browser, signaling);
  const b = await openPeerPage(browser, signaling);
  const responder = a.publicKey < b.publicKey ? b : a;
  const opener = a.publicKey < b.publicKey ? a : b;
  await hold(responder.page, "accept");
  await startSession(a.page, b.publicKey);
  await startSession(b.page, a.publicKey);
  await expect
    .poll(() =>
      opener.page.evaluate(() => window.sent.some((s) => s.type === "connect")),
    )
    .toBe(true);
  await opener.page.evaluate(() =>
    window.approvals.remove(window.approvals.list()[0]),
  );
  await expect
    .poll(() => opener.page.evaluate(() => window.transports.length))
    .toBe(0);
  expect(
    await opener.page.evaluate(() => ({
      peers: window.syncStatus?.peers.length,
      starts: window.starts,
    })),
  ).toEqual({ peers: 0, starts: 0 });
  await responder.page.evaluate(() => window.held?.());
  await opener.page.evaluate(async () => {
    await new Promise((done) => setTimeout(done, 300));
  });
  expect(
    await opener.page.evaluate(() => ({
      transports: window.transports.length,
      starts: window.starts,
    })),
  ).toEqual({ transports: 0, starts: 0 });
  // A re-added key starts a fresh attempt; it never revives the canceled one.
  await opener.page.evaluate(
    (key) => window.approvals.add(key),
    responder.publicKey,
  );
  await expect
    .poll(() =>
      opener.page.evaluate(() => window.syncStatus?.peers[0]?.attempt),
    )
    .toBe("opening");
});

test("approval removal closes an active session without waiting for signaling", async ({
  browser,
  signaling,
}) => {
  const a = await openPeerPage(browser, signaling);
  const b = await openPeerPage(browser, signaling);
  await startSession(a.page, b.publicKey);
  await startSession(b.page, a.publicKey);
  await expect
    .poll(() => a.page.evaluate(() => window.transports.length))
    .toBe(1);
  await expect
    .poll(() => b.page.evaluate(() => window.transports.length))
    .toBe(1);
  await signaling.kill();
  await expect
    .poll(() => a.page.evaluate(() => window.syncStatus?.state))
    .toBe("joining");
  await a.page.evaluate(() =>
    window.approvals.remove(window.approvals.list()[0]),
  );
  for (const { page } of [a, b]) {
    await expect
      .poll(
        () =>
          page.evaluate(() => [
            window.transports[0].transport.closed.aborted,
            window.transports[0].transport.canApply(),
          ]),
        { timeout: 5000 },
      )
      .toEqual([true, false]);
  }
});
