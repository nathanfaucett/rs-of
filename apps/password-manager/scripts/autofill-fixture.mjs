import { writeFile } from "node:fs/promises";
import { parse } from "valibot";
import { LoginSchema } from "../src/lib/vault/secrets/secret.ts";
import { snapshot } from "../src/lib/vault/storage/autofill.ts";
import { importPassword } from "../src/lib/vault/storage/crypto.ts";

const now = new Date().toISOString();
const login = parse(LoginSchema, {
  id: crypto.randomUUID(),
  kind: "login",
  name: "Example",
  username: "alice",
  secret: "test secret",
  createdAt: now,
  updatedAt: now,
  uris: [{ uri: "https://example.org/login" }],
});
const encrypted = await snapshot(await importPassword("test master"), [login]);
await writeFile(
  "src-tauri/autofill/tests/vault.json",
  `${JSON.stringify(JSON.parse(encrypted), null, 2)}\n`
);
