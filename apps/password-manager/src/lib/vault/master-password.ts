import { wordlist } from "@scure/bip39/wordlists/english.js";
import { randomIndex } from "./secrets/generate-password";

export const MINIMUM_MASTER_PASSWORD_LENGTH = 12;
const PASSPHRASE_WORDS = 6;
/** The top zxcvbn score, because an attacker can guess offline with a copy of the vault. */
const REQUIRED_SCORE = 4;

/** Why a new master password is refused and how to improve it, or undefined if it is accepted. */
export async function masterPasswordIssue(password: string): Promise<string | undefined> {
  if (password.length < MINIMUM_MASTER_PASSWORD_LENGTH) {
    return `This password is too short. Add uncommon words until it has at least ${MINIMUM_MASTER_PASSWORD_LENGTH} characters.`;
  }
  const { strength } = await import("./password-strength");
  const { score, feedback } = strength.check(password);
  if (score >= REQUIRED_SCORE) return undefined;
  const suggestions = feedback.suggestions.length
    ? feedback.suggestions
    : ["Add another uncommon word."];
  return [feedback.warning ?? "This password is easy to guess.", ...suggestions].join(" ");
}

export function generatePassphrase(): string {
  return Array.from(
    { length: PASSPHRASE_WORDS },
    () => wordlist[randomIndex(wordlist.length)]
  ).join(" ");
}
