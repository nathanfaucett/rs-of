/**
 * Password generation. Every draw comes from the platform CSPRNG, and rejected
 * draws keep the value uniform, so no character position is biased.
 */

export type CharacterSet = "lowercase" | "uppercase" | "digits" | "symbols";

const alphabets: Record<CharacterSet, string> = {
  lowercase: "abcdefghijklmnopqrstuvwxyz",
  uppercase: "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
  digits: "0123456789",
  symbols: "!@#$%^&*()-_=+[]{};:,.?/",
};

export const defaultCharacterSets: readonly CharacterSet[] = [
  "lowercase",
  "uppercase",
  "digits",
  "symbols",
];
export const minimumPasswordLength = 8;
export const maximumPasswordLength = 128;
export const defaultPasswordLength = 20;
export const GeneratorLengthKey = "generatorLength";

const moduloLimit = 2 ** 32;

/** One uniform index below `limit`, from a CSPRNG draw. */
export function randomIndex(limit: number): number {
  const space = moduloLimit - (moduloLimit % limit);
  const draw = new Uint32Array(1);
  for (;;) {
    crypto.getRandomValues(draw);
    const value = draw[0] ?? 0;
    if (value < space) return value % limit;
  }
}

/** Draws one character from each set, fills the rest from their union, then shuffles. */
function shuffle<T>(items: T[]): T[] {
  for (let index = items.length - 1; index > 0; index -= 1) {
    const swap = randomIndex(index + 1);
    const current = items[index];
    items[index] = items[swap] as T;
    items[swap] = current as T;
  }
  return items;
}

export function generatePassword(
  length: number = defaultPasswordLength,
  sets: readonly CharacterSet[] = defaultCharacterSets
): string {
  const unique = new Set(sets);
  if (
    !Number.isInteger(length) ||
    length < minimumPasswordLength ||
    length > maximumPasswordLength ||
    length < unique.size
  ) {
    throw new Error(
      `Password length must be a whole number from ${minimumPasswordLength} to ${maximumPasswordLength}.`
    );
  }
  if (unique.size === 0) throw new Error("Choose at least one character set.");
  const characters = [...unique].flatMap((set) => (alphabets[set] ?? "").split(""));
  if (characters.length === 0) throw new Error("Choose at least one character set.");
  const chosen = [...unique].map((set) => {
    const alphabet = alphabets[set] ?? "";
    return alphabet.charAt(randomIndex(alphabet.length));
  });
  for (let index = chosen.length; index < length; index += 1) {
    chosen.push(characters[randomIndex(characters.length)] as string);
  }
  return shuffle(chosen).join("");
}

/** Rough strength of a password in bits, from its length and alphabet size. */
export function passwordEntropyBits(length: number, sets: readonly CharacterSet[]): number {
  const size = [...new Set(sets)].reduce((total, set) => total + (alphabets[set] ?? "").length, 0);
  if (size === 0) return 0;
  return Math.round(Math.log2(size) * length);
}
