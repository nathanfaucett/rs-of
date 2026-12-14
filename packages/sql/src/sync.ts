/** Roles for a two-sided ordered-frame exchange. */
export type SyncRole = "initiator" | "responder";

/** Caller-owned ordered byte frames and synchronous admission. */
export interface SyncTransport {
  send(frame: Uint8Array): Promise<void>;
  receive(): Promise<Uint8Array>;
  canApply(): boolean;
}
