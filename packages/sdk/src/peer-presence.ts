import type { SignalingRoom } from "@ofsdk/signaling-client";
import type { PeerApprovals } from "./peer-approvals.js";

export type ApprovedPeer = Readonly<{
  publicKey: string;
  /** Unverified discovery hint, not an authenticated connection. */
  presence: "recent" | "absent" | "unknown";
}>;

export function watchApprovedPeers(
  approvals: PeerApprovals,
  room: SignalingRoom | undefined,
  listener: (peers: readonly ApprovedPeer[]) => void
): () => void {
  const publish = () => {
    const hints =
      !room || room.closed.aborted
        ? undefined
        : new Set(room.peers.map(({ metadata: { publicKey } }) => publicKey));
    listener(
      approvals.list().map((publicKey) => ({
        publicKey,
        presence: !hints ? "unknown" : hints.has(publicKey) ? "recent" : "absent",
      }))
    );
  };
  const unwatchRoom = room?.watch(publish);
  const unwatchAcl = approvals.watch(publish);
  return () => {
    unwatchAcl();
    unwatchRoom?.();
  };
}
