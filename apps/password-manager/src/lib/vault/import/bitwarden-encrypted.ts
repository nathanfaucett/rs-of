import { expand } from "@noble/hashes/hkdf.js";
import { sha256 } from "@noble/hashes/sha2.js";
import * as v from "valibot";
import type { ItemSnapshot } from "../folder";
import { fromBase64, toBase64 } from "../storage/crypto";
import {
  BITWARDEN_MAX_BYTES,
  BitwardenFormatError,
  encodeBitwardenJson,
  parseBitwardenJson,
} from "./bitwarden";

/** The export password does not open the file. Damaged data has the same result. */
export class BitwardenPasswordError extends BitwardenFormatError {}

const utf8 = new TextEncoder();
const iterations = 600_000;
const integer = (min: number, max: number) =>
  v.pipe(v.number(), v.integer(), v.minValue(min), v.maxValue(max));
const common = {
  encrypted: v.literal(true),
  passwordProtected: v.literal(true),
  salt: v.pipe(v.string(), v.regex(/^[A-Za-z0-9+/]{22}==$/)),
  encKeyValidation_DO_NOT_EDIT: v.string(),
  data: v.string(),
};
const envelope = v.variant("kdfType", [
  v.strictObject({
    ...common,
    kdfType: v.literal(0),
    kdfIterations: integer(5_000, 2_000_000),
    kdfMemory: v.nullish(v.null()),
    kdfParallelism: v.nullish(v.null()),
  }),
  v.strictObject({
    ...common,
    kdfType: v.literal(1),
    kdfIterations: integer(2, 10),
    kdfMemory: integer(16, 256),
    kdfParallelism: integer(1, 16),
  }),
]);
type Kdf =
  | Pick<
      Extract<v.InferOutput<typeof envelope>, { kdfType: 0 }>,
      "kdfType" | "salt" | "kdfIterations"
    >
  | Pick<
      Extract<v.InferOutput<typeof envelope>, { kdfType: 1 }>,
      "kdfType" | "salt" | "kdfIterations" | "kdfMemory" | "kdfParallelism"
    >;

// Bitwarden's export KDF uses the salt text. Argon2id hashes that text before derivation.
async function keys(password: string, config: Kdf) {
  const secret = utf8.encode(password);
  const salt = utf8.encode(config.salt);
  const { subtle } = crypto;
  let root: Uint8Array | undefined;
  let enc: Uint8Array | undefined;
  let mac: Uint8Array | undefined;
  try {
    if (config.kdfType === 0) {
      const material = await subtle.importKey("raw", secret, "PBKDF2", false, ["deriveBits"]);
      root = new Uint8Array(
        await subtle.deriveBits(
          { name: "PBKDF2", salt, hash: "SHA-256", iterations: config.kdfIterations },
          material,
          256
        )
      );
    } else {
      const { argon2idAsync } = await import("@noble/hashes/argon2.js");
      root = await argon2idAsync(secret, sha256(salt), {
        t: config.kdfIterations,
        m: config.kdfMemory * 1024,
        p: config.kdfParallelism,
        dkLen: 32,
      });
    }
    enc = expand(sha256, root, utf8.encode("enc"), 32);
    mac = expand(sha256, root, utf8.encode("mac"), 32);
    const [cipher, authentication] = await Promise.all([
      subtle.importKey("raw", Uint8Array.from(enc), "AES-CBC", false, ["encrypt", "decrypt"]),
      subtle.importKey("raw", Uint8Array.from(mac), { name: "HMAC", hash: "SHA-256" }, false, [
        "sign",
        "verify",
      ]),
    ]);
    return { cipher, authentication };
  } finally {
    secret.fill(0);
    root?.fill(0);
    enc?.fill(0);
    mac?.fill(0);
  }
}

type Keys = Awaited<ReturnType<typeof keys>>;

function signedBytes(iv: ArrayBuffer, ciphertext: ArrayBuffer) {
  const bytes = new Uint8Array(iv.byteLength + ciphertext.byteLength);
  bytes.set(new Uint8Array(iv));
  bytes.set(new Uint8Array(ciphertext), iv.byteLength);
  return bytes;
}

function decode(value: string) {
  if (!value.startsWith("2.")) throw new Error("Unsupported Bitwarden cipher type");
  const parts = value.slice(2).split("|", 4);
  const [encodedIv, encodedCiphertext, encodedMac] = parts;
  if (parts.length !== 3 || !encodedIv || !encodedCiphertext || !encodedMac)
    throw new Error("Invalid Bitwarden cipher");
  const iv = fromBase64(encodedIv);
  const ciphertext = fromBase64(encodedCiphertext);
  const mac = fromBase64(encodedMac);
  if (
    iv.byteLength !== 16 ||
    !ciphertext.byteLength ||
    ciphertext.byteLength % 16 ||
    mac.byteLength !== 32
  )
    throw new Error("Invalid Bitwarden cipher lengths");
  return { iv, ciphertext, mac };
}

async function open(value: ReturnType<typeof decode>, { cipher, authentication }: Keys) {
  const { iv, ciphertext, mac } = value;
  if (!(await crypto.subtle.verify("HMAC", authentication, mac, signedBytes(iv, ciphertext))))
    throw new Error("Invalid Bitwarden authentication tag");
  const plaintext = await crypto.subtle.decrypt({ name: "AES-CBC", iv }, cipher, ciphertext);
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(plaintext);
  } finally {
    new Uint8Array(plaintext).fill(0);
  }
}

async function seal(value: string, { cipher, authentication }: Keys) {
  const iv = crypto.getRandomValues(new Uint8Array(16));
  const plaintext = utf8.encode(value);
  try {
    const ciphertext = await crypto.subtle.encrypt({ name: "AES-CBC", iv }, cipher, plaintext);
    const mac = await crypto.subtle.sign(
      "HMAC",
      authentication,
      signedBytes(iv.buffer, ciphertext)
    );
    return `2.${toBase64(iv)}|${toBase64(ciphertext)}|${toBase64(mac)}`;
  } finally {
    plaintext.fill(0);
  }
}

export async function parseBitwardenEncryptedJson(
  json: string,
  password: string
): Promise<ItemSnapshot> {
  if (new Blob([json]).size > BITWARDEN_MAX_BYTES)
    throw new BitwardenFormatError("This import exceeds the 16 MiB limit.");
  let data: unknown;
  try {
    data = JSON.parse(json.replace(/^\uFEFF/, ""));
  } catch {
    throw new BitwardenFormatError("The file is not valid JSON.");
  }
  if (
    data &&
    typeof data === "object" &&
    "encrypted" in data &&
    data.encrypted === true &&
    !("passwordProtected" in data && data.passwordProtected === true)
  ) {
    throw new BitwardenFormatError(
      "Account-restricted exports require the original Bitwarden account. Use a password-protected export instead."
    );
  }
  const parsed = v.safeParse(envelope, data);
  if (!parsed.success)
    throw new BitwardenFormatError(
      "Invalid password-protected Bitwarden JSON or unsupported key settings."
    );
  let plaintext: string;
  try {
    const check = decode(parsed.output.encKeyValidation_DO_NOT_EDIT);
    const contents = decode(parsed.output.data);
    const key = await keys(password, parsed.output);
    await open(check, key);
    plaintext = await open(contents, key);
  } catch {
    throw new BitwardenPasswordError("Wrong export password or damaged Bitwarden file.");
  }
  return parseBitwardenJson(plaintext);
}

export async function encodeBitwardenEncryptedJson(
  snapshot: ItemSnapshot,
  password: string
): Promise<string> {
  if (!password) throw new BitwardenFormatError("Enter an export password.");
  const data = encodeBitwardenJson(snapshot);
  // Padding, Base64 and envelope overhead have to fit the same import limit.
  if (Math.ceil(new Blob([data]).size / 3) * 4 + 1024 > BITWARDEN_MAX_BYTES)
    throw new BitwardenFormatError("This encrypted export would exceed the 16 MiB import limit.");
  const kdf = {
    kdfType: 0,
    kdfIterations: iterations,
    salt: toBase64(crypto.getRandomValues(new Uint8Array(16))),
  } as const;
  const key = await keys(password, kdf);
  const [check, contents] = await Promise.all([seal(crypto.randomUUID(), key), seal(data, key)]);
  return JSON.stringify(
    {
      encrypted: true,
      passwordProtected: true,
      ...kdf,
      encKeyValidation_DO_NOT_EDIT: check,
      data: contents,
    },
    null,
    2
  );
}
