import { isPeerKey } from "./peer-identity.js";

/** A local ACL. The caller loads and persists keys outside any synchronized store. */
export class PeerApprovals {
  readonly #localKey: string;
  readonly #persist: (
    keys: readonly string[],
    change: { key: string; approved: boolean }
  ) => void | Promise<void>;
  readonly #denied = new Map<string, symbol>();
  readonly #signals = new Map<string, AbortController>();
  readonly #watchers = new Set<(keys: readonly string[]) => void>();
  #saved: Set<string>;
  #pending = Promise.resolve();

  constructor(
    localKey: string,
    keys: Iterable<string> = [],
    persist: (
      keys: readonly string[],
      change: { key: string; approved: boolean }
    ) => void | Promise<void> = () => {}
  ) {
    if (!isPeerKey(localKey)) throw new Error("Invalid Peer key");
    this.#localKey = localKey;
    this.#persist = persist;
    this.#saved = new Set(keys);
    for (const key of this.#saved) this.#validate(key);
  }

  list(): readonly string[] {
    return Object.freeze([...this.#saved].filter((key) => !this.#denied.has(key)));
  }

  watch(listener: (keys: readonly string[]) => void): () => void {
    this.#watchers.add(listener);
    listener(this.list());
    return () => this.#watchers.delete(listener);
  }

  /** Captures one approval. Removal aborts it even if a later add approves the same key. */
  signal(key: string): AbortSignal {
    if (!this.#approved(key)) return AbortSignal.abort(new Error("Peer is not approved"));
    let controller = this.#signals.get(key);
    if (!controller) {
      controller = new AbortController();
      this.#signals.set(key, controller);
    }
    return controller.signal;
  }

  async add(key: string): Promise<void> {
    this.#validate(key);
    const denial = this.#denied.get(key);
    await this.#queue(async () => {
      if (this.#approved(key)) return;
      const next = new Set(this.#saved).add(key);
      await this.#save(next, { key, approved: true }, "Could not save Peer approval");
      if (this.#denied.get(key) === denial) this.#denied.delete(key);
      if (this.#approved(key)) this.#publish();
    });
  }

  async remove(key: string): Promise<void> {
    this.invalidate(key);
    const denial = this.#denied.get(key);
    await this.#queue(async () => {
      const next = new Set(this.#saved);
      next.delete(key);
      await this.#save(
        next,
        { key, approved: false },
        "Peer removal is not durable; retry removal"
      );
      if (this.#denied.get(key) === denial) this.#denied.delete(key);
    });
  }

  /** Stop using an approval revoked by another local runtime, without writing the ACL. */
  invalidate(key: string): void {
    this.#validate(key);
    const approved = this.#approved(key);
    this.#denied.set(key, Symbol());
    const controller = this.#signals.get(key);
    this.#signals.delete(key);
    controller?.abort(new Error("Peer approval was removed"));
    if (approved) this.#publish();
  }

  #approved(key: string): boolean {
    return this.#saved.has(key) && !this.#denied.has(key);
  }

  #validate(key: string): void {
    if (!isPeerKey(key) || key === this.#localKey) throw new Error("Invalid Peer key");
  }

  async #save(
    keys: Set<string>,
    change: { key: string; approved: boolean },
    failure: string
  ): Promise<void> {
    try {
      await this.#persist(Object.freeze([...keys]), change);
    } catch {
      throw new Error(failure);
    }
    this.#saved = keys;
  }

  #queue(run: () => Promise<void>): Promise<void> {
    const result = this.#pending.then(run);
    this.#pending = result.catch(() => {});
    return result;
  }

  #publish(): void {
    const snapshot = this.list();
    for (const listener of this.#watchers) listener(snapshot);
  }
}
