/** Stable identity for every Logger record. */
export function newId(): string {
  return crypto.randomUUID();
}
