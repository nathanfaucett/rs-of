import { assert, expect, it } from "vitest";
import {
  encodeBitwardenCsv,
  encodeBitwardenJson,
  parseBitwardenCsv,
  parseBitwardenJson,
} from "./bitwarden";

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

// Field names follow the desktop-v2026.11.2 CardExport, IdentityExport, and SshKeyExport models.
const card = {
  cardholderName: "Example User",
  brand: "Visa",
  number: "0000000000000000",
  expMonth: "01",
  expYear: "2030",
  code: "001",
};
const identity = {
  title: "Mx",
  firstName: "Example",
  middleName: "",
  lastName: "User",
  address1: "1 Example Way",
  address2: null,
  address3: "District 1",
  city: "Example City",
  state: "Example State",
  postalCode: "00001",
  country: "Example Country",
  company: "Example Company",
  email: "user@example.test",
  phone: "+1 000 000 0000",
  ssn: "000-00-0000",
  username: "example",
  passportNumber: "000000001",
  licenseNumber: "000000002",
};
const sshKey = {
  privateKey: "synthetic\nprivate key",
  publicKey: "synthetic public key",
  keyFingerprint: "synthetic fingerprint",
};

it("preserves all card, identity and SSH key JSON fields, but refuses CSV export", () => {
  const typed = [
    { type: 3, name: "Card", card },
    { type: 4, name: "Identity", identity },
    { type: 5, name: "SSH key", sshKey },
  ].map((item) => ({ ...item, folderId: folders[0].id }));
  const snapshot = parseBitwardenJson(file(typed));
  expect(snapshot.items).toMatchObject([
    { kind: "card", card },
    { kind: "identity", identity },
    { kind: "sshKey", sshKey },
  ]);
  expect(() => encodeBitwardenCsv(snapshot)).toThrow("only logins and secure notes");
  const json = JSON.parse(encodeBitwardenJson(snapshot));
  expect(json.items).toMatchObject(
    typed.map((item) => ({ ...item, folderId: snapshot.folders[0]?.id }))
  );
});

it.each([
  { ...login, type: 3 },
  { type: 3, name: "Card", card: { ...card, unknown: "synthetic-value" } },
  { type: 4, name: "Identity", identity: { passportNumber: 123 } },
  { type: 5, name: "SSH key", sshKey: { ...sshKey, privateKey: " " } },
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
      /^Invalid or unsupported Bitwarden data at item 2 \(.+\)\. No items were imported\.$/
    );
  }
);

it("reports the failing field without exposing input values or unknown keys", () => {
  const invalidUri = {
    ...login,
    login: { ...login.login, uris: [{ uri: "https://private.example", match: 99 }] },
  };
  expect(() => parseBitwardenJson(file([note, invalidUri]))).toThrow(
    /^Invalid or unsupported Bitwarden data at item 2 \(login\.uris\[1\]\.match\)\. No items were imported\.$/
  );
  expect(() =>
    parseBitwardenJson(file([{ ...login, login: { ...login.login, "secret-key-name": "secret" } }]))
  ).toThrow(
    /^Invalid or unsupported Bitwarden data at item 1 \(login\[unknown field\]\)\. No items were imported\.$/
  );
});

it("preserves passkeys in JSON and rejects CSV export instead of dropping them", () => {
  const fido2Credentials = [
    {
      credentialId: "synthetic-id",
      keyType: "public-key",
      keyAlgorithm: "ECDSA",
      keyCurve: "P-256",
      keyValue: "synthetic-key",
      rpId: "example.test",
      counter: "0",
      discoverable: "false",
      creationDate: date,
    },
  ];
  const snapshot = parseBitwardenJson(
    JSON.stringify({ items: [{ type: 1, name: "Passkey login", login: { fido2Credentials } }] })
  );
  expect(parseBitwardenJson(encodeBitwardenJson(snapshot)).items[0]).toMatchObject({
    fido2Credentials,
  });
  expect(() => encodeBitwardenCsv(snapshot)).toThrow("CSV cannot keep passkeys");
});

it("rejects encrypted, malformed, and orphaned imports", () => {
  expect(() => parseBitwardenJson("{")).toThrow("not valid JSON");
  expect(() => parseBitwardenJson('{"encrypted":true,"data":"opaque"}')).toThrow(
    "password-protected JSON"
  );
  expect(() => parseBitwardenJson(file([{ ...login, folderId: "missing" }]))).toThrow(
    "missing folder"
  );
  expect(() =>
    parseBitwardenJson(
      JSON.stringify({ encrypted: false, folders: [folders[0], folders[0]], items: [] })
    )
  ).toThrow("duplicate folder IDs");
});

it("omits Trash from JSON", () => {
  const snapshot = parseBitwardenJson(file());
  const [deleted] = snapshot.items;
  assert(deleted);
  deleted.deletedAt = date;
  deleted.history = Array.from({ length: 6 }, () => ({ secret: "trash-example", changedAt: date }));
  const result = JSON.parse(encodeBitwardenJson(snapshot));
  expect(result.folders).toEqual(snapshot.folders);
  expect(result.items).toEqual([expect.objectContaining({ type: 2 })]);
});

it("keeps the full password history for recovery into of", () => {
  const passwordHistory = Array.from({ length: 6 }, () => ({
    password: "synthetic-history",
    lastUsedDate: date,
  }));
  const snapshot = parseBitwardenJson(file([{ ...login, passwordHistory }]));
  expect(parseBitwardenJson(encodeBitwardenJson(snapshot)).items[0]?.history).toEqual(
    snapshot.items[0]?.history
  );
});

it("accepts the official minimal custom login and secure note shapes", () => {
  const snapshot = parseBitwardenJson(
    `\uFEFF${JSON.stringify({
      items: [
        { type: 1, name: "Login", login: {} },
        { type: 2, name: "Note", secureNote: {} },
      ],
    })}`
  );
  expect(snapshot.folders).toEqual([]);
  expect(snapshot.items).toMatchObject([
    { kind: "login", folderId: null },
    { kind: "secureNote", type: 0, folderId: null },
  ]);
  expect(() =>
    parseBitwardenJson(JSON.stringify({ items: [{ ...note, secureNote: { type: 1 } }] }))
  ).toThrow("unsupported");
});

const olderHeader =
  "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp";
const currentHeader = olderHeader.replace("reprompt,", "reprompt,archivedDate,");
const csvLogin =
  '"Example, Inc.",1,login,Login,"line 1\r\n日本語, ""test""","label: value\nother: ",0,,"https://example.test,https://other.test",example,"password, ""example""",seed';

it("imports the CSV example from Bitwarden's Condition a Bitwarden .csv or .json guide", () => {
  const documentedCsv = `${olderHeader}
Social,1,login,Twitter,,,0,twitter.com,me@example.com,password123,
,,login,EVGA,,,,https://www.evga.com/support/login.asp,hello@bitwarden.com,fakepassword,TOTPSEED123
,,login,My Bank,Bank PIN is 1234,"PIN: 1234",,https://www.wellsfargo.com/home.jhtml,john.smith,password123456,
,,note,My Note,"This is a secure note.",,,,,`;
  const snapshot = parseBitwardenCsv(documentedCsv);
  const [folder] = snapshot.folders;
  assert(folder);
  expect(folder.name).toBe("Social");
  expect(snapshot.items).toMatchObject([
    { kind: "login", name: "Twitter", folderId: folder.id, favorite: true },
    { kind: "login", name: "EVGA", totp: "TOTPSEED123" },
    { kind: "login", name: "My Bank", fields: [{ name: "PIN", value: "1234" }] },
    { kind: "secureNote", name: "My Note", notes: "This is a secure note." },
  ]);
  expect(() => encodeBitwardenCsv(snapshot)).toThrow("login URIs or match rules");
  expect(parseBitwardenJson(encodeBitwardenJson(snapshot)).items).toMatchObject([
    { kind: "login", uris: [{ uri: "twitter.com", match: null }] },
    { kind: "login" },
    { kind: "login" },
    { kind: "secureNote" },
  ]);
});

it("imports the documented CSV header and current personal exports", () => {
  const minimal = parseBitwardenCsv(
    `${olderHeader}\n,,login,Login Name,,,,,,\n,,note,Secure Note Name,,,,,,`
  );
  expect(minimal.items.map(({ kind }) => kind)).toEqual(["login", "secureNote"]);
  const parsed = parseBitwardenCsv(
    `\uFEFF${currentHeader}\r\n${csvLogin}\r\n"Example, Inc.",,note,Note,,,,,,,,\r\n`
  );
  const [folder] = parsed.folders;
  assert(folder);
  expect(parsed.items).toMatchObject([
    {
      kind: "login",
      folderId: folder.id,
      favorite: true,
      notes: 'line 1\r\n日本語, "test"',
      fields: [
        { name: "label", value: "value", type: "text" },
        { name: "other", value: null, type: "text" },
      ],
      uris: [{ uri: "https://example.test" }, { uri: "https://other.test" }],
      secret: 'password, "example"',
      totp: "seed",
    },
    { kind: "secureNote", folderId: folder.id },
  ]);
  const record = parsed.items[0];
  assert(record?.kind === "login");
  record.uris.push({ uri: "https://example.test/a,b", match: null });
  expect(() => encodeBitwardenCsv(parsed)).toThrow("carriage returns");
  record.notes = record.notes?.replaceAll("\r\n", "\n");
  const encoded = encodeBitwardenCsv(parsed);
  expect(encoded.split("\r\n")[0]).toBe(currentHeader);
  expect(parseBitwardenCsv(encoded).items).toMatchObject(
    parsed.items.map(({ id, folderId, createdAt, updatedAt, ...item }) => item)
  );
});

it.each([
  ',,login,"secret-example',
  ',,login,"secret-example"x,,,,,,,,',
  ",,card,secret-example,,,,,,,,",
  `,,login,secret-example,,,,${date},,,,`,
  ",,login,secret-example,,,1,,,,,",
  ",,note,Note,,,,,,secret-example,,",
  ",,login,secret-example",
  ",,note,Note,,secret-example,,,,,,",
])("rejects unsupported or malformed mixed CSV without exposing cell values", (row) => {
  expect(() => parseBitwardenCsv(`${currentHeader}\n${csvLogin}\n${row}`)).toThrow(
    /^Bitwarden CSV row 3: [^.]+\. No items were imported\.$/
  );
});

it("rejects other CSV headers without exposing column names", () => {
  expect(() => parseBitwardenCsv(olderHeader.replace("folder", "collections"))).toThrow(
    "personal Bitwarden CSV export"
  );
});

it("gives the same reason to refuse CSV export for any item order", () => {
  const { items, folders } = parseBitwardenJson(
    file([login, note, { type: 3, name: "Card", card }])
  );
  const reversed = [...items].reverse();
  for (const ordered of [items, reversed]) {
    expect(() => encodeBitwardenCsv({ folders, items: ordered })).toThrow(
      "only logins and secure notes"
    );
  }

  const csv = parseBitwardenCsv(
    `${currentHeader}\n,,login,First,=1,,,,,,,\n,,login,Second,,,,,,,,`
  );
  csv.items[1]?.history.push({ secret: "example", changedAt: date });
  for (const ordered of [csv.items, [...csv.items].reverse()]) {
    expect(() => encodeBitwardenCsv({ folders: [], items: ordered })).toThrow("password history");
  }
});

it("omits Trash from CSV but rejects active history, formulas, and empty folders", () => {
  const snapshot = parseBitwardenCsv(`${currentHeader}\n${csvLogin}\n,,login,Trash,,,,,,,,`);
  const [active, trash] = snapshot.items;
  assert(active && trash);
  active.notes = null;
  trash.deletedAt = date;
  trash.history.push({ secret: "example", changedAt: date });
  expect(parseBitwardenCsv(encodeBitwardenCsv(snapshot)).items).toHaveLength(1);
  active.history.push({ secret: "example", changedAt: date });
  expect(() => encodeBitwardenCsv(snapshot)).toThrow("password history");
  active.history.pop();
  active.notes = '=HYPERLINK("https://example.test")';
  expect(() => encodeBitwardenCsv(snapshot)).toThrow("spreadsheet");
  active.notes = null;
  active.folderId = null;
  expect(() => encodeBitwardenCsv(snapshot)).toThrow("empty folders");
});
