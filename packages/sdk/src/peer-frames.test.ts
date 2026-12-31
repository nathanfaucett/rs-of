import { expect, it } from "vitest";
import { frameConnection, type PeerConnection } from "./peer-frames.js";

/** Two connections over ordered in-memory data channels. */
function pair(): [PeerConnection, PeerConnection] {
  const channels = [0, 1].map(() => ({
    onmessage: undefined as ((event: { data: ArrayBuffer }) => void) | undefined,
    send(_data: Uint8Array) {},
  }));
  const abort = new AbortController();
  return channels.map((channel, side) => {
    const other = channels[1 - side];
    channel.send = (data) => {
      const copy = new Uint8Array(data).buffer;
      queueMicrotask(() => other?.onmessage?.({ data: copy }));
    };
    return frameConnection(
      channel as unknown as RTCDataChannel,
      side ? "responder" : "initiator",
      abort.signal,
      () => abort.abort()
    );
  }) as [PeerConnection, PeerConnection];
}

it("holds back a sender that outpaces its reader instead of closing", async () => {
  const [sender, receiver] = pair();
  let sent = 0;
  const sending = (async () => {
    for (let index = 0; index < 200; index++) {
      await sender.send(new Uint8Array(64 * 1024).fill(index));
      sent++;
    }
  })();
  await new Promise((resolve) => setTimeout(resolve));
  // 2 MiB of the 12.5 MiB is in flight.
  expect(sent).toBe(32);
  for (let index = 0; index < 200; index++) {
    const frame = await receiver.receive();
    expect([frame.length, frame[0]]).toEqual([64 * 1024, index]);
  }
  await sending;
  expect(receiver.closed.aborted).toBe(false);
});

it("fails a held send when the connection closes", async () => {
  const [sender] = pair();
  const frame = new Uint8Array(1024 * 1024);
  await sender.send(frame);
  await sender.send(frame);
  const held = sender.send(frame);
  sender.close();
  await expect(held).rejects.toThrow("Peer transport closed");
});
