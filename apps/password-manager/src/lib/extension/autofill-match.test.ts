import { expect, test } from "vitest";
import type { Login, UriMatchType } from "$lib/vault/secrets/secret";
import { matchAutofillItems } from "./autofill-match";

function login(uri: string, match: UriMatchType | null, overrides: Partial<Login> = {}): Login {
  return {
    id: "login-a",
    kind: "login",
    name: "Example",
    username: "alice",
    secret: "password",
    totp: "seed",
    notes: "private note",
    favorite: false,
    fields: [],
    history: [],
    createdAt: "2026-01-01T00:00:00Z",
    updatedAt: "2026-01-01T00:00:00Z",
    uris: [{ uri, match }],
    ...overrides,
  };
}

test.each<{ rule: UriMatchType | null; uri: string; page: string; matches: boolean }>([
  {
    rule: "domain",
    uri: "https://example.co.uk",
    page: "https://login.example.co.uk",
    matches: true,
  },
  { rule: null, uri: "https://account.example.com", page: "https://example.com", matches: true },
  {
    rule: "domain",
    uri: "https://alice.github.io",
    page: "https://login.alice.github.io",
    matches: true,
  },
  { rule: "domain", uri: "https://alice.github.io", page: "https://bob.github.io", matches: false },
  { rule: "domain", uri: "https://example.co.uk", page: "https://other.co.uk", matches: false },
  { rule: "domain", uri: "http://127.0.0.1", page: "http://127.0.0.2", matches: false },
  {
    rule: "host",
    uri: "https://EXAMPLE.com:8443/a",
    page: "https://example.com:8443/b",
    matches: true,
  },
  {
    rule: "host",
    uri: "https://example.com:8443",
    page: "https://example.com:9443",
    matches: false,
  },
  { rule: "host", uri: "https://EXAMPLE.com", page: "https://sub.example.com", matches: false },
  {
    rule: "startsWith",
    uri: "https://example.com/login",
    page: "https://example.com/login/next",
    matches: true,
  },
  {
    rule: "startsWith",
    uri: "https://example.com",
    page: "https://example.com.evil.test",
    matches: false,
  },
  {
    rule: "startsWith",
    uri: "https://example.com/login",
    page: "http://example.com/login",
    matches: false,
  },
  {
    rule: "exact",
    uri: "https://example.com/Login",
    page: "https://example.com/login",
    matches: false,
  },
  { rule: "never", uri: "https://example.com", page: "https://example.com", matches: false },
])("$rule: $uri against $page yields $matches", ({ uri, rule, page, matches }) => {
  expect(matchAutofillItems(page, [login(uri, rule)])).toHaveLength(matches ? 1 : 0);
});

test.each([
  [String.raw`^https://example\.com/login/[0-9]+$`, "https://example.com/login/12", true],
  [String.raw`^https://example\.com/login/[0-9]+$`, "https://example.com/login/no", false],
  [String.raw`^https://example\.com/login|.*`, "https://other.test/login", false],
  [String.raw`^https://.*\.example\.com/login`, "https://sub.example.com/login", false],
  [String.raw`^https://example\.com/(a)\1$`, "https://example.com/aa", false],
  [String.raw`^https://example\.com/[`, "https://example.com/login", false],
  [String.raw`^https://example\.com/(a+)+$`, `https://example.com/${"a".repeat(2000)}!`, false],
] as const)("checks regex rule %s", (pattern, page, matches) => {
  expect(matchAutofillItems(page, [login(pattern, "regex")])).toHaveLength(matches ? 1 : 0);
});

test.each([
  "",
  "about:blank",
  "file:///login",
  "https:example.com",
  "https:///example.com",
  "https://@example.com",
  "https://user@example.com",
])("rejects unsafe page URL %s", (page) => {
  expect(matchAutofillItems(page, [login("https://example.com", "domain")])).toEqual([]);
});

test("ranks each live login once by its best rule, then favorite, name, and ID", () => {
  const root = "https://example.com/";
  const page = `${root}login`;
  const items = [
    login(root, "startsWith", { id: "prefix" }),
    login(root, "domain", { id: "domain", favorite: true }),
    login(root, "host", { id: "host" }),
    login(page, "exact", { id: "deleted", deletedAt: "2026-01-02T00:00:00Z" }),
    login(page, "exact", { id: "exact-b" }),
    login(page, "exact", { id: "exact-a" }),
    login(root, "domain", {
      id: "exact-favorite",
      favorite: true,
      name: "Z",
      uris: [
        { uri: root, match: "domain" },
        { uri: page, match: "exact" },
      ],
    }),
    login(String.raw`^https://example\.com/login$`, "regex", { id: "regex", favorite: true }),
    { ...login(page, "exact", { id: "note" }), kind: "secureNote" as const, type: 0 as const },
  ];
  expect(matchAutofillItems(page, items).map(({ id }) => id)).toEqual([
    "exact-favorite",
    "exact-a",
    "exact-b",
    "host",
    "domain",
    "regex",
    "prefix",
  ]);
});

test("an exact match returns only identity, name, and username", () => {
  expect(
    matchAutofillItems("https://example.com/login", [login("https://EXAMPLE.com/login", "exact")])
  ).toEqual([{ id: "login-a", name: "Example", username: "alice" }]);
});
