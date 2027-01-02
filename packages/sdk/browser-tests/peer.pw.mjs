import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { test as base, expect } from "@playwright/test";

const signalingServer = fileURLToPath(
  new URL("../../../target/debug/signaling-server", import.meta.url)
);

const test = base.extend({
  peers: async ({ browser }, use) => {
    const server = spawn(process.env.SIGNALING_SERVER_BIN ?? signalingServer, [], {
      env: {
        ...process.env,
        HOST: "127.0.0.1",
        PORT: "0",
        SIGNAL_USERNAME: "owner",
        SIGNAL_PASSWORD: "p@ss:word",
      },
      stdio: ["ignore", "pipe", "inherit"],
    });
    try {
      const line = (await createInterface({ input: server.stdout })[Symbol.asyncIterator]().next())
        .value;
      const password = encodeURIComponent("p@ss:word");
      const url = `ws://owner:${password}@${line.split(" ").at(-1)}`;
      const pages = await Promise.all([browser.newPage(), browser.newPage()]);
      const keys = await Promise.all(
        pages.map(async (page, i) => {
          await page.goto("/packages/sql/browser-tests/history-sync.html");
          return page.evaluate(
            async ({ url, i }) => {
              const { hex } = await import("/packages/sdk/esm/peer-identity.js");
              const { SignalingRoom } = await import("/packages/signaling-client/esm/room.js");
              const pair = await crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
              const publicKey = hex(
                new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey))
              );
              window.identity = {
                publicKey,
                sign: async (bytes) =>
                  new Uint8Array(await crypto.subtle.sign("Ed25519", pair.privateKey, bytes)),
              };
              window.signalingUrl = url;
              window.room = await SignalingRoom.join(url, "12".repeat(32));
              window.api = await import("/packages/sdk/esm/peer-transport.js");
              window.db = await sql.Database.open("bound");
              window.client = db.client();
              await db.replaceInitialRestoreTag(
                undefined,
                new TextEncoder().encode("demo"),
                () => true
              );
              await client.executeRaw("CREATE TABLE entries (id INTEGER PRIMARY KEY)");
              await client.executeRaw(`INSERT INTO entries VALUES (${i + 1})`);
              return publicKey;
            },
            { url, i }
          );
        })
      );
      await Promise.all(
        pages.map((p, i) =>
          p.evaluate(
            async (peer) => {
              const { PeerApprovals } = await import("/packages/sdk/esm/peer-approvals.js");
              window.options = {
                identity,
                room,
                peer,
                approvals: new PeerApprovals(identity.publicKey, [peer]),
                scope: {
                  protocol: "demo",
                  store: "demo",
                  kind: "sql",
                  version: 7,
                },
              };
            },
            keys[1 - i]
          )
        )
      );
      await Promise.all(
        pages.map((p) =>
          p.evaluate(() => {
            const RTC = window.RTCPeerConnection;
            window.starts = 0;
            window.RTCPeerConnection = class extends RTC {
              constructor(...args) {
                super(...args);
                window.starts++;
              }
            };
            const send = room.send.bind(room);
            window.sent = [];
            room.send = (to, msg) => {
              sent.push(msg.body[0]);
              if (msg.body[0] === window.hold) {
                window.held = () => send(to, msg);
                return;
              }
              send(to, msg);
            };
            window.start = (op) => {
              window.cancel = new AbortController();
              window.result = api[op]({
                ...options,
                signal: cancel.signal,
              }).then(
                (c) => {
                  window.conn = c;
                  return true;
                },
                () => false
              );
            };
          })
        )
      );
      await use(pages);
    } finally {
      server.kill();
    }
  },
});
test("paced fallback discovers a peer without metadata despite clock skew", async ({ peers }) => {
  const [a, b] = peers;
  await b.evaluate(() => room.close());
  await a.evaluate(async () => {
    const { SignalingRoom } = await import("/packages/signaling-client/esm/room.js");
    window.otherRooms = [];
    for (let i = 0; i < 34; i++) {
      otherRooms.push(await SignalingRoom.join(signalingUrl, room.roomId));
    }
  });
  const target = await b.evaluate(async () => {
    const { SignalingRoom } = await import("/packages/signaling-client/esm/room.js");
    window.room = await SignalingRoom.join(signalingUrl, room.roomId);
    options.room = room;
    const now = Date.now;
    Date.now = () => now() - 4_000;
    return room.id;
  });
  await a.waitForFunction((id) => room.peers.at(-1)?.id === id, target);
  await attempt(peers);
  await expect
    .poll(() => a.evaluate(() => sent.filter((type) => type === "connect").length))
    .toBeGreaterThan(32);
  expect(await Promise.all(peers.map((page) => page.evaluate(() => result)))).toEqual([true, true]);
  expect(await a.evaluate(() => room.closed.aborted)).toBe(false);
});

test("a departed Room peer reports a generic send error without closing the sender", async ({
  peers: [a, b],
}) => {
  const departed = await b.evaluate(() => {
    const id = room.id;
    room.close();
    return id;
  });
  await a.waitForFunction((id) => !room.peers.some((peer) => peer.id === id), departed);
  const outcome = await a.evaluate(async (id) => {
    const args = await new Promise((resolve) => {
      const off = room.onError((...details) => {
        off();
        resolve(details);
      });
      room.send(id, { body: ["test"] });
    });
    return [args, room.closed.aborted];
  }, departed);
  expect(outcome).toEqual([[], false]);
});

test("isolated peers attach selected SQL owners; removal fences the old session", async ({
  peers: pages,
}) => {
  const [a, b] = pages;
  await attempt(pages);
  await Promise.all(pages.map((p) => p.evaluate(() => result)));
  await Promise.all(pages.map((p) => p.evaluate(() => db.synchronizeHistory(conn, conn.role))));
  await Promise.all(
    pages.map((p, i) =>
      p.evaluate(async (id) => {
        conn.close();
        client.close();
        db.close();
        window.db = await sql.Database.open("bound");
        window.client = db.client();
        await client.executeRaw(`INSERT INTO entries VALUES (${id})`);
      }, i + 3)
    )
  );
  await b.evaluate(() => {
    window.pending = api.acceptPeerTransport(options);
  });
  await Promise.all([
    a.evaluate(async () => {
      window.conn = await api.openPeerTransport(options);
    }),
    b.evaluate(async () => {
      window.conn = await pending;
    }),
  ]);
  await Promise.all(pages.map((p) => p.evaluate(() => room.close())));
  await a.evaluate(() => conn.send(new Uint8Array(1048576).fill(41)));
  expect(
    await b.evaluate(async () => {
      const x = await conn.receive();
      return [x.length, x.every((b) => b === 41)];
    })
  ).toEqual([1048576, true]);
  for (const rows of await Promise.all(
    pages.map((p) =>
      p.evaluate(async () => {
        await db.synchronizeHistory(conn, conn.role);
        return (await client.executeRaw("SELECT id FROM entries ORDER BY id"))[0].rows.map(
          (row) => row[0].value
        );
      })
    )
  ))
    expect(rows.map(Number)).toEqual([1, 2, 3, 4]);
  expect(
    await a.evaluate(async () => {
      const blocked = conn.receive().then(
        () => false,
        () => true
      );
      await options.approvals.remove(options.peer);
      await options.approvals.add(options.peer);
      return [
        await blocked,
        conn.canApply(),
        await conn.send(new Uint8Array()).then(
          () => false,
          () => true
        ),
      ];
    })
  ).toEqual([true, false, true]);
});
async function attempt([a, b]) {
  await b.evaluate(() => start("acceptPeerTransport"));
  await a.evaluate(() => start("openPeerTransport"));
}
async function stop(pages) {
  await Promise.all(
    pages.map((p) =>
      p.evaluate(async () => {
        cancel.abort();
        await result;
      })
    )
  );
}
async function noRTC(pages) {
  for (const p of pages)
    expect(
      await p.evaluate(() => [starts, sent.includes("offer"), sent.includes("answer")])
    ).toEqual([0, false, false]);
}
for (const mismatch of ["opener", "responder", "protocol", "kind", "store", "version", "key"]) {
  test(`no WebRTC for ${mismatch} mismatch`, async ({ peers }) => {
    const [a, b] = peers;
    if (["opener", "responder"].includes(mismatch))
      await (mismatch === "opener" ? a : b).evaluate(() => options.approvals.remove(options.peer));
    else if (mismatch === "key")
      await b.evaluate(() => {
        identity.sign = async () => new Uint8Array(64);
      });
    else
      await b.evaluate((field) => {
        options.scope[field] = field === "version" ? 8 : "other";
      }, mismatch);
    await attempt(peers);
    if (mismatch === "opener") expect(await a.evaluate(() => result)).toBe(false);
    else {
      await expect.poll(() => a.evaluate(() => sent.includes("connect"))).toBe(true);
      await a.waitForTimeout(150);
    }
    await stop(peers);
    await noRTC(peers);
  });
}
for (const fault of ["expired", "replay", "revoked"])
  test(`ignores ${fault} acceptance`, async ({ peers }) => {
    const [a, b] = peers;
    await b.evaluate(() => {
      window.hold = "accept";
    });
    await attempt(peers);
    await expect.poll(() => b.evaluate(() => !!window.held)).toBe(true);
    if (fault === "expired")
      await a.evaluate(() => {
        const now = performance.now();
        performance.now = () => now + 60_000;
      });
    if (fault === "revoked")
      await a.evaluate(async () => {
        await options.approvals.remove(options.peer);
        await options.approvals.add(options.peer);
      });
    if (fault === "replay") {
      await a.evaluate(async () => {
        cancel.abort();
        await result;
        start("openPeerTransport");
      });
    }
    await b.evaluate(() => held());
    await a.waitForTimeout(150);
    await stop(peers);
    await noRTC(peers);
  });
test("revocation during negotiation closes before a fresh retry", async ({ peers }) => {
  const [a, b] = peers;
  await a.evaluate(() => {
    window.hold = "offer";
  });
  await attempt(peers);
  await expect.poll(() => a.evaluate(() => !!window.held)).toBe(true);
  await a.evaluate(async () => {
    await options.approvals.remove(options.peer);
    await options.approvals.add(options.peer);
    window.hold = undefined;
  });
  expect(await a.evaluate(() => result)).toBe(false);
  await stop(peers);
  await attempt(peers);
  expect(await Promise.all(peers.map((p) => p.evaluate(() => result)))).toEqual([true, true]);
  expect(await b.evaluate(() => starts)).toBe(1);
});
test("a stalled handshake expires and releases the peer scope for retry", async ({ peers }) => {
  const [, b] = peers;
  await Promise.all(peers.map((page) => page.clock.install()));
  await b.evaluate(() => {
    window.hold = "answer";
  });
  await attempt(peers);
  await expect.poll(() => b.evaluate(() => !!window.held)).toBe(true);
  await Promise.all(peers.map((page) => page.clock.fastForward(31_000)));
  expect(await Promise.all(peers.map((page) => page.evaluate(() => result)))).toEqual([
    false,
    false,
  ]);

  await b.evaluate(() => {
    window.hold = undefined;
  });
  await attempt(peers);
  expect(await Promise.all(peers.map((page) => page.evaluate(() => result)))).toEqual([true, true]);
});

test("simultaneous opens choose one offerer; a full queue holds back the sender", async ({
  peers,
}) => {
  await Promise.all(peers.map((p) => p.evaluate(() => start("openPeerTransport"))));
  expect(await Promise.all(peers.map((p) => p.evaluate(() => result)))).toEqual([true, true]);
  for (const p of peers)
    expect(await p.evaluate(() => [starts, conn.role])).toEqual([
      1,
      await p.evaluate(() => (identity.publicKey < options.peer ? "initiator" : "responder")),
    ]);
  await peers[0].evaluate(() => {
    window.framesSent = 0;
    window.sending = (async () => {
      for (let i = 0; i < 129; i++, framesSent++) await conn.send(new Uint8Array());
    })();
  });
  await expect.poll(() => peers[0].evaluate(() => framesSent)).toBe(128);
  await peers[1].evaluate(async () => {
    for (let i = 0; i < 129; i++) await conn.receive();
  });
  await peers[0].evaluate(() => sending);
  await Promise.all(peers.map((p) => p.evaluate(() => conn.close())));
  await attempt(peers);
  expect(await Promise.all(peers.map((p) => p.evaluate(() => result)))).toEqual([true, true]);
  expect(
    await peers[0].evaluate(() =>
      conn.send(new Uint8Array(1048577)).then(
        () => false,
        () => true
      )
    )
  ).toBe(true);
});
test("SQL rejects a received batch after removal and re-add before apply", async ({ peers }) => {
  const [a, b] = peers;
  await attempt(peers);
  await Promise.all(peers.map((p) => p.evaluate(() => result)));
  await b.evaluate(() => {
    window.serving = db.synchronizeHistory(conn, conn.role).catch(() => {});
  });
  expect(
    await a.evaluate(async () => {
      let removed = false;
      const frames = {
        ...conn,
        receive: async () => {
          const frame = await conn.receive();
          // The first received row state: StateChunks (7) or DeltaChunks (8).
          if (!removed && (frame[0] === 7 || frame[0] === 8)) {
            await options.approvals.remove(options.peer);
            await options.approvals.add(options.peer);
            removed = true;
          }
          return frame;
        },
      };
      const failed = await db.synchronizeHistory(frames, conn.role).then(
        () => false,
        () => true
      );
      const rows = (await client.executeRaw("SELECT id FROM entries"))[0].rows;
      return [removed, failed, rows.length, Number(rows[0][0].value)];
    })
  ).toEqual([true, true, 1, 1]);
});
test("connects when the browser loses a message that the responder sends first", async ({
  peers,
}) => {
  // Chromium can lose a message that arrives while the opener's channel opens.
  await peers[1].evaluate(() => {
    const RTC = window.RTCPeerConnection;
    const send = RTCDataChannel.prototype.send;
    const heard = new WeakSet();
    window.RTCPeerConnection = class extends RTC {
      constructor(...args) {
        super(...args);
        this.addEventListener("datachannel", ({ channel }) =>
          channel.addEventListener("message", () => heard.add(channel), { once: true })
        );
      }
    };
    RTCDataChannel.prototype.send = function (data) {
      if (heard.has(this)) send.call(this, data);
    };
  });
  await attempt(peers);
  expect(await Promise.all(peers.map((p) => p.evaluate(() => result)))).toEqual([true, true]);
});
test("connects when the channel opens before the answer is reported as applied", async ({
  peers,
}) => {
  await peers[0].evaluate(() => {
    const RTC = window.RTCPeerConnection;
    window.RTCPeerConnection = class extends RTC {
      #applying = false;
      async setRemoteDescription(description) {
        this.#applying = true;
        await super.setRemoteDescription(description);
        await new Promise((resolve) => this.addEventListener("connectionstatechange", resolve));
        await new Promise((resolve) => setTimeout(resolve, 200));
        this.#applying = false;
      }
      get remoteDescription() {
        return this.#applying ? null : super.remoteDescription;
      }
    };
  });
  await attempt(peers);
  expect(await Promise.all(peers.map((p) => p.evaluate(() => result)))).toEqual([true, true]);
});
test("substituted signaling cannot create responder RTC", async ({ peers }) => {
  const [a, b] = peers;
  await a.evaluate(() => {
    const send = room.send;
    room.send = (to, msg) => {
      if (msg.body[0] === "offer") msg.body[4] += "a=inactive\r\n";
      send(to, msg);
    };
  });
  await attempt(peers);
  await expect.poll(() => a.evaluate(() => sent.includes("offer"))).toBe(true);
  await b.waitForTimeout(150);
  await stop(peers);
  expect(await b.evaluate(() => starts)).toBe(0);
});
test("proof for a different DTLS fingerprint does not admit an owner", async ({ peers }) => {
  await peers[0].evaluate(() => {
    const sign = identity.sign;
    identity.sign = (bytes) => {
      const tuple = JSON.parse(new TextDecoder().decode(bytes));
      if (tuple[0] === "of/direct-peer/proof/v1") {
        tuple[tuple.length - 1] = "another fingerprint";
        return sign(new TextEncoder().encode(JSON.stringify(tuple)));
      }
      return sign(bytes);
    };
  });
  await attempt(peers);
  expect(await Promise.all(peers.map((p) => p.evaluate(() => result)))).toEqual([false, false]);
});
test("receiver rejects an oversized declared frame before delivery", async ({ peers }) => {
  await attempt(peers);
  await Promise.all(peers.map((p) => p.evaluate(() => result)));
  await peers[0].evaluate(() => {
    const orig = RTCDataChannel.prototype.send;
    RTCDataChannel.prototype.send = function (chunk) {
      new DataView(chunk.buffer).setUint32(0, 0xffffffff);
      orig.call(this, chunk);
    };
    return conn.send(new Uint8Array(1));
  });
  expect(
    await peers[1].evaluate(() =>
      conn.receive().then(
        () => false,
        () => true
      )
    )
  ).toBe(true);
});

test("queued receive bytes are bounded independently of frame count", async ({ peers: [a, b] }) => {
  await attempt([a, b]);
  await Promise.all([a, b].map((p) => p.evaluate(() => result)));
  // A peer that ignores the send window writes to the channel itself.
  await a.evaluate(async () => {
    const send = RTCDataChannel.prototype.send;
    let dc;
    RTCDataChannel.prototype.send = function (chunk) {
      dc = this;
      send.call(this, chunk);
    };
    await conn.send(new Uint8Array());
    RTCDataChannel.prototype.send = send;
    const length = 1048576;
    for (let i = 0; i < 3 && dc.readyState === "open"; i++) {
      for (let offset = 0; offset < length; offset += 16380) {
        const chunk = new Uint8Array(4 + Math.min(16380, length - offset));
        new DataView(chunk.buffer).setUint32(0, length);
        dc.send(chunk);
      }
      while (dc.bufferedAmount && dc.readyState === "open")
        await new Promise((r) => setTimeout(r, 10));
    }
  });
  await expect.poll(() => b.evaluate(() => conn.closed.aborted)).toBe(true);
  expect(
    await b.evaluate(() =>
      conn.receive().then(
        () => false,
        () => true
      )
    )
  ).toBe(true);
});

test("direct replica sync over WebRTC sends the database once, then only changes", async ({
  peers,
}, testInfo) => {
  test.slow();
  const [a, b] = peers;
  const rows = 400;
  const rowBytes = 20 * 1024;
  await attempt(peers);
  await Promise.all(peers.map((p) => p.evaluate(() => result)));
  const initiator = (await a.evaluate(() => conn.role)) === "initiator" ? a : b;
  await Promise.all(
    peers.map((p) =>
      p.evaluate(async () => {
        window.replica = await sql.Database.open("webrtc-replica");
        window.sentBytes = 0;
        window.sync = async () => {
          window.sentBytes = 0;
          await replica.syncDirectReplica(
            {
              role: conn.role,
              closed: conn.closed,
              canApply: () => conn.canApply(),
              receive: () => conn.receive(),
              send(frame) {
                window.sentBytes += frame.byteLength;
                return conn.send(frame);
              },
              close: () => conn.close(),
            },
            {
              scope: "demo",
              peerKey: options.peer,
              records: [{ table: "items", identity: "id", envelope: ["body"] }],
              validate: async () => {},
            }
          );
          return window.sentBytes;
        };
      })
    )
  );
  await initiator.evaluate(
    async ({ rows, rowBytes }) => {
      const writer = replica.client();
      await writer.executeRaw("CREATE TABLE items (id TEXT PRIMARY KEY, body BLOB)");
      for (let row = 0; row < rows; row++) {
        const body = new Uint8Array(rowBytes);
        crypto.getRandomValues(body);
        await writer.executeRaw(
          `INSERT INTO items VALUES ('${row}', X'${Array.from(body, (byte) => byte.toString(16).padStart(2, "0")).join("")}')`
        );
      }
      writer.close();
    },
    { rows, rowBytes }
  );
  async function round() {
    const bytes = await Promise.all(peers.map((p) => p.evaluate(() => sync())));
    return bytes[0] + bytes[1];
  }
  // Each round needs its own connection. The attempt returns the same roles.
  async function reconnect() {
    await Promise.all(peers.map((p) => p.evaluate(() => conn.close())));
    await attempt(peers);
    await Promise.all(peers.map((p) => p.evaluate(() => result)));
  }
  const first = await round();
  await reconnect();
  const idle = await round();
  await initiator.evaluate(async () => {
    const writer = replica.client();
    await writer.executeRaw("UPDATE items SET body = X'00' WHERE id = '7'");
    writer.close();
  });
  await reconnect();
  const edit = await round();
  testInfo.annotations.push({ type: "bytes", description: JSON.stringify({ first, idle, edit }) });
  console.log(`WebRTC bytes: first ${first}, idle ${idle}, one edit ${edit}`);
  const data = rows * rowBytes;
  expect(first).toBeGreaterThan(data);
  expect(first).toBeLessThan(data * 1.5);
  expect(idle).toBeLessThan(2_000);
  // The edited row state moves in both directions, and no other row moves.
  expect(edit).toBeLessThan(rowBytes * 3);
  const revisions = await Promise.all(
    peers.map((p) => p.evaluate(async () => String(await replica.historyRevision())))
  );
  expect(revisions[0]).toBe(revisions[1]);
});

test("an active receiver gets a 5.4 MB burst in order over WebRTC", async ({ peers }) => {
  const [sender, receiver] = peers;
  await attempt(peers);
  expect(await Promise.all(peers.map((page) => page.evaluate(() => result)))).toEqual([true, true]);

  const [sent, received] = await Promise.all([
    sender.evaluate(async () => {
      for (let index = 0; index < 6; index++) {
        await conn.send(new Uint8Array(900_000).fill(index));
      }
      return !conn.closed.aborted;
    }),
    receiver.evaluate(async () => {
      for (let index = 0; index < 6; index++) {
        const frame = await conn.receive();
        if (frame.length !== 900_000 || !frame.every((byte) => byte === index)) return false;
      }
      return !conn.closed.aborted;
    }),
  ]);
  expect([sent, received]).toEqual([true, true]);
});
