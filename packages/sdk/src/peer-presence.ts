import { SignalingRoom } from "@ofsdk/signaling-client";
import type { PeerApprovals } from "./peer-approvals.js";
import type { PeerIdentity } from "./peer-identity.js";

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

export type PeerPresenceOptions = Readonly<{
  signalingUrl: string;
  roomId: string;
  identity: PeerIdentity;
  approvals: PeerApprovals;
}>;

/**
 * Watch approved Peer presence hints in one Room. The SDK joins the Room; the caller keeps no
 * Room handle and no transport is opened. Presence never grants approval.
 */
export function watchPeerPresence(
  { signalingUrl, roomId, identity, approvals }: PeerPresenceOptions,
  listener: (peers: readonly ApprovedPeer[]) => void
): () => void {
  const stop = new AbortController();
  let unwatch = watchApprovedPeers(approvals, undefined, listener);
  void SignalingRoom.join(signalingUrl, roomId, { publicKey: identity.publicKey }, stop.signal)
    .then((room) => {
      if (stop.signal.aborted) {
        room.close();
        return;
      }
      unwatch();
      unwatch = watchApprovedPeers(approvals, room, listener);
    })
    .catch(() => {
      // Signaling is unavailable; the approved list stays visible with unknown presence.
    });
  return () => {
    // Unsubscribe first: closing the Room notifies the roster watchers it still holds.
    unwatch();
    stop.abort();
  };
}
