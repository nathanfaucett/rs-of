import { assert, expect, it } from "vitest";
import { encodeBitwardenJson, parseBitwardenJson } from "./bitwarden";

const date = "2025-02-01T10:30:00.000Z";
const login = {
  id: "source-login",
  folderId: "source-folder",
  organizationId: null,
  collectionIds: [],
  type: 1,
  reprompt: 0,
  name: "Login",
  notes: "A note\n日本語",
  favorite: true,
  fields: [
    { name: "Text", value: "", type: 0 },
    { name: "PIN", value: "0001", type: 1 },
    { name: "Remember", value: "true", type: 2 },
  ],
  passwordHistory: [{ password: "older-example", lastUsedDate: date }],
  creationDate: date,
  revisionDate: date,
  login: {
    username: "example",
    password: "password-example",
    totp: "seed-example",
    fido2Credentials: [],
    httpAuthenticationEnabled: false,
    uris: [null, 0, 1, 2, 3, 4, 5].map((match) => ({ uri: "https://example.test", match })),
  },
};
const note = { name: "Secure note", type: 2, secureNote: { type: 0 }, notes: "Synthetic note" };
const folders = [
  { id: "source-folder", name: "Example" },
  { id: "empty-folder", name: "Example" },
] as const;
const file = (items: unknown[] = [login, note]) =>
  JSON.stringify({ encrypted: false, folders, items });

it("maps personal Bitwarden records both ways without using source IDs for writes", () => {
  const snapshot = parseBitwardenJson(file());
  const [folder] = snapshot.folders;
  const [importedLogin] = snapshot.items;
  assert(folder && importedLogin);
  expect(snapshot.folders.map(({ name }) => name)).toEqual(["Example", "Example"]);
  expect(folder.id).not.toBe(folders[0].id);
  expect(snapshot.items[0]).toMatchObject({
    kind: "login",
    folderId: folder.id,
    notes: login.notes,
    favorite: true,
    secret: login.login.password,
    username: login.login.username,
    totp: login.login.totp,
    createdAt: date,
    updatedAt: date,
    fields: [
      { type: "text", value: "" },
      { type: "hidden", value: "0001" },
      { type: "boolean", value: "true" },
    ],
    history: [{ secret: "older-example", changedAt: date }],
    uris: [null, "domain", "host", "startsWith", "exact", "regex", "never"].map((match) => ({
      match,
    })),
  });
  expect(importedLogin.id).not.toBe(login.id);
  expect(snapshot.items[1]).toMatchObject({
    kind: "secureNote",
    notes: note.notes,
    folderId: null,
  });
  const encoded = encodeBitwardenJson(snapshot);
  expect(JSON.parse(encoded)).toMatchObject({
    encrypted: false,
    folders: snapshot.folders,
    items: [
      {
        type: 1,
        folderId: folder.id,
        login: { uris: login.login.uris },
        passwordHistory: login.passwordHistory,
      },
      { type: 2, folderId: null, secureNote: { type: 0 } },
    ],
  });
  const roundTrip = parseBitwardenJson(encoded);
  const [roundTripFolder] = roundTrip.folders;
  assert(roundTripFolder);
  expect(roundTrip.items).toEqual(
    snapshot.items.map((item, index) => ({
      ...item,
      id: roundTrip.items[index]?.id,
      folderId: index === 0 ? roundTripFolder.id : null,
    }))
  );
});

it.each([
  { ...login, type: 3 },
  { ...login, organizationId: "org" },
  { ...login, collectionIds: ["collection"] },
  { ...login, attachments: [{ id: "attachment" }] },
  { ...login, reprompt: 1 },
  { ...login, archivedDate: date },
  { ...login, deletedDate: date },
  { ...login, fields: [{ name: "Linked", type: 3, linkedId: 100 }] },
  { ...login, login: { ...login.login, fido2Credentials: [{}] } },
  { ...login, login: { ...login.login, httpAuthenticationEnabled: true } },
  { ...login, login: { ...login.login, uris: [{ uri: "https://example.test", match: 99 }] } },
  { ...login, unknown: "synthetic-confidential-value" },
])(
  "rejects unsupported data in a mixed file without including values in the error",
  (unsupported) => {
    expect(() => parseBitwardenJson(file([note, unsupported]))).toThrow(
      /^Invalid or unsupported Bitwarden data at item 2\. No items were imported\.$/
    );
  }
);

it("rejects encrypted, malformed, and orphaned imports and refuses to omit Trash on export", () => {
  expect(() => parseBitwardenJson("{")).toThrow("not valid JSON");
  expect(() => parseBitwardenJson('{"encrypted":true,"data":"opaque"}')).toThrow(
    "Encrypted Bitwarden files"
  );
  expect(() => parseBitwardenJson(file([{ ...login, folderId: "missing" }]))).toThrow(
    "missing folder"
  );
  expect(() =>
    parseBitwardenJson(
      JSON.stringify({ encrypted: false, folders: [folders[0], folders[0]], items: [] })
    )
  ).toThrow("duplicate folder IDs");
  const snapshot = parseBitwardenJson(file());
  const [deleted] = snapshot.items;
  assert(deleted);
  deleted.deletedAt = date;
  expect(() => encodeBitwardenJson(snapshot)).toThrow("Trash");
});

it("refuses export when Bitwarden would truncate password history", () => {
  const passwordHistory = Array.from({ length: 6 }, () => ({
    password: "synthetic-history",
    lastUsedDate: date,
  }));
  const snapshot = parseBitwardenJson(file([{ ...login, passwordHistory }]));
  expect(() => encodeBitwardenJson(snapshot)).toThrow("at most five password history entries");
});
