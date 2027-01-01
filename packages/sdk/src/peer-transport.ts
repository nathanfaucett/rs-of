import type { SignalingRoom } from "@ofsdk/signaling-client";
import type { PeerApprovals } from "./peer-approvals.js";
import { frameConnection, type PeerConnection } from "./peer-frames.js";
import { hex, type PeerIdentity, verifyPeerSignature } from "./peer-identity.js";

export type { PeerConnection } from "./peer-frames.js";
export interface PeerTransportOptions {
  room: SignalingRoom;
  identity: PeerIdentity;
  approvals: PeerApprovals;
  peer: string;
  scope: Readonly<{
    protocol: string;
    kind: string;
    store: string;
    version?: number;
  }>;
  signal?: AbortSignal;
  /** `stun:` or `stuns:` URLs. Without them, only devices on one network can connect. */
  stunServers?: readonly string[];
}

/** Both devices agreed to connect, but no network path between them worked. */
export class PeerUnreachableError extends Error {
  override name = "PeerUnreachableError";

  constructor() {
    super("The devices could not reach each other over their networks");
  }
}

export function checkStunServers(servers: readonly string[]): readonly string[] {
  if (!servers.every((url) => /^stuns?:[^\s@/?#]+$/.test(url)))
    throw new Error("Invalid STUN server URL");
  return Object.freeze([...servers]);
}

const bytes = (value: unknown) => new TextEncoder().encode(JSON.stringify(value));
const nonce = () => crypto.randomUUID();
type Scope = PeerTransportOptions["scope"];
const scopeBinding = ({ protocol, kind, store, version }: Scope) => [
  protocol,
  kind,
  store,
  ...(version === undefined ? [] : [version]),
];
const transcript = (
  room: SignalingRoom,
  binding: ReturnType<typeof scopeBinding>,
  from: string,
  to: string,
  fromId: string,
  toId: string,
  body: unknown
) => bytes(["of/direct-peer/v1", room.roomId, binding, from, to, fromId, toId, body]);

function signedMessage(payload: unknown) {
  if (!payload || typeof payload !== "object" || !("body" in payload) || !("signature" in payload))
    return;
  const { body, signature } = payload;
  if (!Array.isArray(body) || body.length !== 5) return;
  const [type, id, until, cookie, data] = body as unknown[];
  if (
    typeof type !== "string" ||
    typeof id !== "string" ||
    id.length !== 36 ||
    typeof until !== "number" ||
    !Number.isSafeInteger(until) ||
    typeof cookie !== "string" ||
    typeof data !== "string"
  )
    return;
  return { body, signature, type, id, until, cookie, data };
}

function isConnectRequest({
  type,
  until,
  cookie,
  data,
}: NonNullable<ReturnType<typeof signedMessage>>) {
  const remaining = until - Date.now();
  return (
    type === "connect" &&
    remaining > -CLOCK_SKEW &&
    remaining <= TTL + CLOCK_SKEW &&
    !cookie &&
    !data
  );
}

/** Wake an idle consumer for an approved, signed request in its exact scope. */
export function watchPeerRequests(
  room: SignalingRoom,
  identity: PeerIdentity,
  approvals: PeerApprovals,
  scope: Scope,
  wake: (peer: string) => void
): () => void {
  const binding = scopeBinding(scope);
  let active = true;
  const off = room.onMessage(({ from, payload }) => {
    const message = signedMessage(payload);
    if (!message || !isConnectRequest(message)) return;
    for (const peer of approvals.list()) {
      const acl = approvals.signal(peer);
      const signed = transcript(
        room,
        binding,
        peer,
        identity.publicKey,
        from,
        room.id,
        message.body
      );
      void verifyPeerSignature(peer, signed, message.signature).then((valid) => {
        if (valid && active && !room.closed.aborted && !acl.aborted && isConnectRequest(message))
          wake(peer);
      });
    }
  });
  return () => {
    active = false;
    off();
  };
}
// One ordered connection per approved Peer per scope. Different scopes for the same
// Peer, such as the SQL history scope and a File System scope, run in parallel.
const busy = new WeakMap<AbortSignal, Set<string>>();
const TTL = 30_000;
// An opener gives up a request that gets no answer within PROBE_TTL of its last probe or
// message: the approving device may register its answer path after the request was
// already delivered, and this Room may hold several connections for the same Device. The
// request deadline covers the whole exchange after the answer arrives.
const PROBE_TTL = 2_000;
const CLOCK_SKEW = 5_000;
// Share the discovery budget across attempts on one socket. Leave room for setup messages.
const PROBE_INTERVAL = 80;
// Send the description with the first network addresses. An unanswered STUN request can
// delay complete gathering for longer, so later addresses follow in batches.
const GATHER_WINDOW = 500;
const CANDIDATE_BATCH = 200;
const MAX_CANDIDATES = 64;
const nextProbe = new WeakMap<SignalingRoom, number>();
function fingerprint(desc: RTCSessionDescription | null) {
  const prints = new Set(
    desc?.sdp.match(/^a=fingerprint:sha-256 [0-9a-f:]+\r?$/gim)?.map((s) => s.trim().toLowerCase())
  );
  if (prints.size !== 1) throw Error();
  return [...prints][0];
}
/** Start one attempt. The returned role resolves simultaneous opens. */
export function openPeerTransport(options: PeerTransportOptions) {
  return connect(options, true);
}
/** Admit one request for this exact peer and application-selected scope. */
export function acceptPeerTransport(options: PeerTransportOptions) {
  return connect(options, false);
}
async function connect(
  { room, identity, approvals, peer, scope, signal, stunServers = [] }: PeerTransportOptions,
  opening: boolean
): Promise<PeerConnection> {
  const acl = approvals.signal(peer);
  acl.throwIfAborted();
  const end = new AbortController();
  const closed = AbortSignal.any([end.signal, acl, ...(signal ? [signal] : [])]);
  if (closed.aborted) throw new Error("Peer transport closed");
  const { protocol, kind, store, version } = scope;
  if (
    ![protocol, kind, store].every(
      (s) => typeof s === "string" && s.length > 0 && s.length <= 1024
    ) ||
    (version !== undefined && (!Number.isSafeInteger(version) || version < 1))
  )
    throw new Error("Invalid Peer scope");
  const iceServers = checkStunServers(stunServers).map((urls) => ({ urls }));
  const binding = scopeBinding(scope);
  const exclusive = binding.join("\u0000");
  const taken = busy.get(acl);
  if (room.closed.aborted || taken?.has(exclusive)) throw new Error("Peer transport unavailable");
  if (taken) taken.add(exclusive);
  else busy.set(acl, new Set([exclusive]));
  return new Promise((resolve, reject) => {
    let request: string = nonce(),
      expires = Date.now() + TTL,
      deadline = performance.now() + TTL,
      challenge = "",
      remote = "",
      state = opening ? "request" : "listen";
    let pc: RTCPeerConnection | undefined, channel: RTCDataChannel | undefined;
    // The channel can open before the browser reports the remote description, which a proof needs.
    let described: Promise<void> | undefined;
    let unreachable = false,
      channelOpened = false;
    const localCandidates: RTCIceCandidateInit[] = [];
    const remoteCandidates: RTCIceCandidateInit[] = [];
    let remoteCandidateCount = 0;
    let candidateTimer: ReturnType<typeof setTimeout> | undefined;
    const local = identity.publicKey;
    const close = () => end.abort();
    let timer: ReturnType<typeof setTimeout> | undefined;
    // Discovery probes renew the short wait. After acceptance, the handshake
    // keeps its own deadline until the channel is ready.
    const resetProbeTimer = () => {
      clearTimeout(timer);
      timer = setTimeout(close, PROBE_TTL);
    };
    /** After both descriptions are known, a failure means that the networks did not connect. */
    const connectFailed = () => {
      if (pc?.remoteDescription && !channelOpened) unreachable = true;
      close();
    };
    const scheduleHandshakeTimeout = () => {
      clearTimeout(timer);
      timer = setTimeout(connectFailed, Math.max(0, deadline - performance.now()));
    };
    if (opening) resetProbeTimer();
    // Scope and keys are signed locally; neither scope nor history enters the Room payload.

    const fresh = () => {
      if (closed.aborted || performance.now() >= deadline) throw Error();
    };
    async function send(to: string, type: string, data = "") {
      fresh();
      const body = [type, request, expires, challenge, data];
      const signature = hex(
        await identity.sign(transcript(room, binding, local, peer, room.id, to, body))
      );
      fresh();
      room.send(to, { body, signature });
    }
    function admit(dc: RTCDataChannel) {
      if (
        channel ||
        dc.label !== "of/direct-peer/v1" ||
        !dc.ordered ||
        dc.maxRetransmits !== null ||
        dc.maxPacketLifeTime !== null
      ) {
        close();
        return;
      }
      channel = dc;
      dc.binaryType = "arraybuffer";
      dc.onclose = dc.onerror = close;
      const proof = (key: string) =>
        bytes([
          "of/direct-peer/proof/v1",
          room.roomId,
          binding,
          request,
          expires,
          challenge,
          key,
          ...(opening
            ? [
                local,
                peer,
                fingerprint(pc?.localDescription ?? null),
                fingerprint(pc?.remoteDescription ?? null),
              ]
            : [
                peer,
                local,
                fingerprint(pc?.remoteDescription ?? null),
                fingerprint(pc?.localDescription ?? null),
              ]),
        ]);
      let checking = false,
        verified = false,
        ready = false;
      const prove = async () => {
        await described;
        const sig = hex(await identity.sign(proof(local)));
        fresh();
        dc.send(sig);
      };
      const finish = () => {
        if (!verified || !ready) return;
        fresh();
        state = "live";
        cleanup();
        resolve(frameConnection(dc, opening ? "initiator" : "responder", closed, close));
      };
      dc.onopen = () => {
        channelOpened = true;
        if (opening) void prove().catch(close);
      };
      dc.onmessage = ({ data }) => {
        void (async () => {
          fresh();
          if (data === "ready" && checking && !ready) {
            ready = true;
            finish();
            return;
          }
          if (checking || typeof data !== "string") throw Error();
          checking = true;
          await described;
          if (!(await verifyPeerSignature(peer, proof(peer), data))) throw Error();
          fresh();
          // A browser can lose a message that arrives while its channel opens. The opener's
          // proof shows that its channel is open, so the responder answers only after it.
          if (!opening) await prove();
          verified = true;
          dc.send("ready");
          finish();
        })().catch(close);
      };
    }
    function rtc() {
      fresh();
      const conn = new RTCPeerConnection({ iceServers });
      pc = conn;
      conn.onconnectionstatechange = () => {
        if (conn.connectionState === "failed") connectFailed();
        else if (conn.connectionState === "closed") close();
      };
      conn.onicecandidate = ({ candidate }) => {
        if (candidate?.candidate) localCandidates.push(candidate.toJSON());
      };
      return conn;
    }
    /** Late addresses can only improve the connection, so a failed send does not end it. */
    function sendCandidates() {
      if (closed.aborted || state === "live") return;
      candidateTimer = setTimeout(() => {
        const batch = localCandidates.splice(0);
        if (batch.length > 0)
          void send(remote, "candidates", JSON.stringify(batch)).catch(() => {});
        if (pc?.iceGatheringState !== "complete" || localCandidates.length > 0) sendCandidates();
      }, CANDIDATE_BATCH);
    }
    async function describeRemote(conn: RTCPeerConnection, type: "offer" | "answer", sdp: string) {
      described = conn.setRemoteDescription({ type, sdp });
      await described;
      for (const candidate of remoteCandidates.splice(0)) addCandidate(conn, candidate);
    }
    function addCandidate(conn: RTCPeerConnection, candidate: RTCIceCandidateInit) {
      conn.addIceCandidate(candidate).catch(() => {});
    }
    function receiveCandidates(data: string) {
      const batch: unknown = JSON.parse(data);
      if (!Array.isArray(batch)) throw Error();
      remoteCandidateCount += batch.length;
      if (remoteCandidateCount > MAX_CANDIDATES) throw Error();
      for (const candidate of batch as RTCIceCandidateInit[]) {
        if (pc?.remoteDescription) addCandidate(pc, candidate);
        else remoteCandidates.push(candidate);
      }
    }
    async function describe(conn: RTCPeerConnection, type: "offer" | "answer") {
      await conn.setLocalDescription(
        type === "offer" ? await conn.createOffer() : await conn.createAnswer()
      );
      fresh();
      if (conn.iceGatheringState !== "complete")
        await new Promise<void>((done, fail) => {
          const window = setTimeout(done, GATHER_WINDOW);
          conn.onicegatheringstatechange = () => {
            if (conn.iceGatheringState === "complete") done();
          };
          closed.addEventListener(
            "abort",
            () => {
              clearTimeout(window);
              fail(Error());
            },
            { once: true }
          );
        });
      fresh();
      // The description carries every address found so far.
      localCandidates.length = 0;
      await send(remote, type, conn.localDescription?.sdp);
      if (conn.iceGatheringState !== "complete" || localCandidates.length > 0) sendCandidates();
    }
    const off = room.onMessage(({ from, payload }) => {
      void (async () => {
        const message = signedMessage(payload);
        if (!message) return;
        const { type, id, until, cookie, data, body, signature } = message;
        if (
          !(await verifyPeerSignature(
            peer,
            transcript(room, binding, peer, local, from, room.id, body),
            signature
          )) ||
          closed.aborted
        )
          return;
        if (state === "request") resetProbeTimer();
        if (type === "connect") {
          if (!isConnectRequest(message)) return;
          if (state === "request" && local < peer && !collisions.has(from)) {
            collisions.add(from);
            retry.add(from);
            discover();
            return;
          }
        }
        if (
          type === "connect" &&
          (state === "listen" || (state === "request" && local > peer)) &&
          cookie === "" &&
          data === ""
        ) {
          opening = false;
          request = id;
          expires = until;
          const remaining = Math.min(TTL, until - Date.now() + CLOCK_SKEW);
          deadline = performance.now() + remaining;
          scheduleHandshakeTimeout();
          // A replayed request alone cannot create RTC: the offer must echo this challenge.
          challenge = nonce();
          remote = from;
          state = "accepted";
          await send(remote, "accept");
          return;
        }
        if (id !== request || until !== expires || (remote && remote !== from)) return;
        fresh();
        if (type === "accept" && state === "request" && cookie.length === 36 && data === "") {
          challenge = cookie;
          remote = from;
          state = "offered";
          scheduleHandshakeTimeout();
          const conn = rtc();
          admit(conn.createDataChannel("of/direct-peer/v1"));
          await describe(conn, "offer");
          return;
        }
        if (cookie !== challenge) return;
        if (type === "candidates") receiveCandidates(data);
        else if (type === "offer" && state === "accepted") {
          state = "answering";
          const conn = rtc();
          conn.ondatachannel = (e) => admit(e.channel);
          await describeRemote(conn, type, data);
          await describe(conn, "answer");
        } else if (type === "answer" && state === "offered" && pc) {
          state = "connecting";
          await describeRemote(pc, type, data);
        }
      })().catch(close);
    });
    const collisions = new Set<string>();
    const retry = new Set<string>();
    const tried = new Set<string>();
    let probe: ReturnType<typeof setTimeout> | undefined;
    const discover = () => {
      if (state !== "request" || closed.aborted || probe !== undefined) return;
      const peers = room.peers.filter(({ id }) => !tried.has(id));
      const target =
        retry.values().next().value ??
        (peers.find(({ metadata: { publicKey } }) => publicKey === peer) ?? peers[0])?.id;
      if (!target) return;
      const wait = (nextProbe.get(room) ?? 0) - performance.now();
      if (wait > 0) {
        probe = setTimeout(() => {
          probe = undefined;
          discover();
        }, wait);
        return;
      }
      nextProbe.set(room, performance.now() + PROBE_INTERVAL);
      retry.delete(target);
      tried.add(target);
      resetProbeTimer();
      void send(target, "connect").then(discover).catch(close);
    };
    const unwatch = room.watch(() => {
      if (remote && !room.peers.some(({ id }) => id === remote)) close();
      else discover();
    });
    function cleanup() {
      clearTimeout(timer);
      clearTimeout(probe);
      clearTimeout(candidateTimer);
      off();
      unwatch();
      room.closed.removeEventListener("abort", close);
    }
    closed.addEventListener(
      "abort",
      () => {
        cleanup();
        const taken = busy.get(acl);
        if (taken?.delete(exclusive) && taken.size === 0) busy.delete(acl);
        channel?.close();
        pc?.close();
        reject(unreachable ? new PeerUnreachableError() : new Error("Peer transport closed"));
      },
      { once: true }
    );
    room.closed.addEventListener("abort", close, { once: true });
    discover();
  });
}
