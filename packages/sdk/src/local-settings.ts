import { type Client, Database, Error as KvError, type KvValue, type Transaction } from "@ofsdk/kv";

const MAX_CONFLICTS = 16;

export type LocalSettingsTransaction = Pick<Transaction, "get" | "set" | "delete" | "scanPrefix">;

/** Small device-local settings of one app, kept in one KV database that never syncs. */
export class LocalSettings {
  readonly #name: string;
  #database: Promise<Database> | undefined;

  constructor(name: string) {
    this.#name = name;
  }

  get<T extends KvValue = KvValue>(key: string): Promise<T | undefined> {
    return this.#retry((client) => client.get<T>(key));
  }

  /**
   * Runs one atomic change. If another tab commits first, the change runs again on
   * the new values, so it must not have effects outside the transaction. An error
   * from the change discards all of its writes.
   */
  update<T>(change: (settings: LocalSettingsTransaction) => Promise<T>): Promise<T> {
    return this.#retry(async (client) => {
      const transaction = await client.transaction();
      let result: T;
      try {
        result = await change(transaction);
      } catch (cause) {
        await transaction.rollback().catch(() => {});
        throw cause;
      }
      await transaction.commit();
      return result;
    });
  }

  /** Any step can report that another tab committed since this one started. */
  async #retry<T>(run: (client: Client) => Promise<T>): Promise<T> {
    const client = await this.#client();
    try {
      for (let attempt = 1; ; attempt++) {
        try {
          return await run(client);
        } catch (cause) {
          const conflict = cause instanceof KvError && cause.kind === "rejected";
          if (!conflict || attempt === MAX_CONFLICTS) throw cause;
        }
      }
    } finally {
      client.close();
    }
  }

  async #client() {
    this.#database ??= Database.open(this.#name).catch((cause: unknown) => {
      this.#database = undefined;
      throw cause;
    });
    return (await this.#database).client();
  }
}
