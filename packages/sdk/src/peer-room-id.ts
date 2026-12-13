import { entropyToMnemonic, mnemonicToEntropy } from "@scure/bip39";
import { wordlist } from "@scure/bip39/wordlists/english.js";
import { hex } from "./peer-identity.js";

export function createRoomPhrase(): string {
  return entropyToMnemonic(crypto.getRandomValues(new Uint8Array(16)), wordlist);
}

/** Trims, lowercases, and collapses a 12-word Room phrase. */
export function normalizeRoomPhrase(phrase: string): string {
  const words = phrase.trim().toLowerCase().split(/\s+/);
  if (words.length !== 12 || words.some((word) => word === ""))
    throw new Error("Invalid Room phrase");
  return words.join(" ");
}

export async function deriveRoomId(phrase: string): Promise<string> {
  const words = normalizeRoomPhrase(phrase);
  const label = new TextEncoder().encode("of/direct-peer-room/v1\0");
  const input = new Uint8Array(label.length + 16);
  try {
    input.set(label);
    input.set(mnemonicToEntropy(words, wordlist), label.length);
  } catch {
    throw new Error("Invalid Room phrase");
  }
  return hex(new Uint8Array(await crypto.subtle.digest("SHA-256", input)));
}
