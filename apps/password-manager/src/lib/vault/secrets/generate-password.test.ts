import { afterEach, describe, expect, it, vi } from "vitest";
import {
  defaultCharacterSets,
  generatePassword,
  maximumPasswordLength,
  minimumPasswordLength,
  passwordEntropyBits,
} from "./generate-password";

afterEach(() => vi.unstubAllGlobals());

function stubRandom(values: number[]): void {
  let index = 0;
  vi.stubGlobal("crypto", {
    getRandomValues: (target: Uint32Array) => {
      target[0] = values[index % values.length] ?? 0;
      index += 1;
      return target;
    },
  });
}

describe("generatePassword", () => {
  it("draws every character from the CSPRNG and keeps the length", () => {
    stubRandom([0, 1, 2, 3, 4, 5]);
    const password = generatePassword(12, defaultCharacterSets);
    expect(password).toHaveLength(12);
    expect(new Set(password).size).toBeGreaterThan(1);
  });

  it("uses only characters of the chosen sets", () => {
    const password = generatePassword(40, ["digits"]);
    expect(password).toMatch(/^[0-9]+$/);
    const symbols = generatePassword(40, ["symbols"]);
    expect(symbols).toMatch(/^[!@#$%^&*()\-_=+[\]{};:,.?/]+$/);
  });

  it("keeps at least one character of each chosen set", () => {
    stubRandom(new Array(200).fill(7));
    const password = generatePassword(8, ["lowercase", "uppercase", "digits", "symbols"]);
    expect(password).toMatch(/[a-z]/);
    expect(password).toMatch(/[A-Z]/);
    expect(password).toMatch(/[0-9]/);
    expect(password).toMatch(/[^a-zA-Z0-9]/);
  });

  it.each([8, 20, 128])("generates exactly %i characters", (length) => {
    expect(generatePassword(length)).toHaveLength(length);
  });

  it("rejects a length that is not a whole number in range", () => {
    expect(() => generatePassword(minimumPasswordLength - 1)).toThrow(/length/);
    expect(() => generatePassword(maximumPasswordLength + 1)).toThrow(/length/);
    expect(() => generatePassword(20.5)).toThrow(/length/);
  });

  it("rejects no set and a length shorter than the set count", () => {
    expect(() => generatePassword(20, [])).toThrow(/character set/);
    // One draw per chosen set must fit in the length.
    expect(() => generatePassword(2, ["lowercase", "uppercase", "digits"])).toThrow(/length/);
  });
});

describe("passwordEntropyBits", () => {
  it("grows with the length and the alphabet size", () => {
    expect(passwordEntropyBits(20, ["digits"])).toBeLessThan(
      passwordEntropyBits(20, defaultCharacterSets)
    );
    expect(passwordEntropyBits(40, defaultCharacterSets)).toBeGreaterThan(
      passwordEntropyBits(20, defaultCharacterSets)
    );
    expect(passwordEntropyBits(20, [])).toBe(0);
  });
});
