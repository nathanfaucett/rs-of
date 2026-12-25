import { KvError } from "./error.js";

/** Any JSON-serializable value the database can store or return. */
export type KvValue = string | number | boolean | null | KvValue[] | { [key: string]: KvValue };

export function expiryMillis(value: number): bigint {
  if (!Number.isSafeInteger(value)) {
    throw new KvError("validation", "Expiry must be a safe integer in Unix epoch milliseconds");
  }
  return BigInt(value);
}
