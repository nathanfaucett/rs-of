import { expect, it, vi } from "vitest";
import { PeerApprovals } from "./peer-approvals.js";

const local = "75".repeat(32);
const remote = "c2".repeat(32);

it("lists local approvals across reopen and notifies on changes only", async () => {
  let saved: readonly string[] = [];
  const persist = (keys: readonly string[]) => {
    saved = keys;
  };
  const approvals = new PeerApprovals(local, saved, persist);
  const changes: (readonly string[])[] = [];
  const unwatch = approvals.watch((keys) => changes.push(keys));
  await expect(approvals.add(local)).rejects.toThrow("Invalid Peer key");
  await expect(approvals.add("invalid")).rejects.toThrow("Invalid Peer key");
  await approvals.add(remote);
  await approvals.add(remote);
  const reopened = new PeerApprovals(local, saved, persist);
  expect(reopened.list()).toEqual([remote]);
  unwatch();
  await approvals.remove(remote);
  await approvals.remove(remote);
  expect(saved).toEqual([]);
  expect(changes).toEqual([[], [remote]]);
});

it("revokes current work immediately even if persistence fails, and never revives it", async () => {
  const persist = vi.fn().mockImplementationOnce(() => {
    throw new Error("disk error");
  });
  const approvals = new PeerApprovals(local, [remote], persist);
  const original = approvals.signal(remote);
  expect(original.aborted).toBe(false);
  const removal = approvals.remove(remote);
  expect(original.aborted).toBe(true);
  expect(approvals.list()).toEqual([]);
  expect(approvals.signal(remote).aborted).toBe(true);
  await expect(removal).rejects.toThrow("not durable");
  await approvals.remove(remote);
  await approvals.add(remote);
  expect(approvals.signal(remote).aborted).toBe(false);
  expect(original.aborted).toBe(true);
});
