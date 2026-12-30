import type { Secret } from "../secrets/secret";
import { deriveKey, encrypt, toBase64 } from "./crypto.ts";

export async function snapshot(password: CryptoKey, items: Secret[]) {
  const entries = items.flatMap((item) => {
    if (item.kind !== "login" || item.deletedAt || !item.username || !item.secret) return [];
    const targets = item.uris.flatMap(({ uri, match }) => {
      if (match && match !== "host" && match !== "domain") return [];
      if (/^androidapp:\/\/[\w.]+\/[a-f0-9]{64}$/.test(uri)) return [uri];
      if (!URL.canParse(uri)) return [];
      const url = new URL(uri);
      return url.protocol === "https:" && !url.username && !url.password ? [url.origin] : [];
    });
    return targets.length ? [{ targets, username: item.username, password: item.secret }] : [];
  });
  const salt = crypto.getRandomValues(new Uint8Array(32));
  const key = await deriveKey(password, salt.buffer);
  return JSON.stringify({
    salt: toBase64(salt),
    ...(await encrypt(
      key,
      JSON.stringify(entries),
      new TextEncoder().encode("password-manager/autofill")
    )),
  });
}
