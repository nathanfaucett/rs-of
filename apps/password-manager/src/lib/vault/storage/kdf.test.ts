import { expect, it } from "vitest";
// This specifier is not the one that Vitest replaces, so it reads the production file.
import { PBKDF2_ITERATIONS } from "$lib/vault/storage/kdf";

it("keeps the production key derivation cost", () => {
  expect(PBKDF2_ITERATIONS).toBe(600_000);
});
