import * as v from "valibot";
import { type ItemSnapshot, validateItemSnapshot } from "../folder";
import {
  CardDetailsSchema,
  Fido2CredentialSchema,
  FieldType,
  IdentityDetailsSchema,
  type Secret,
  SshKeyDetailsSchema,
  UriMatchType,
} from "../secrets/secret";

export const BITWARDEN_MAX_BYTES = 16 * 1024 * 1024;

// These arrays follow Bitwarden's numeric enums, not the order of UI options.
const matches = [
  UriMatchType.Domain,
  UriMatchType.Host,
  UriMatchType.StartsWith,
  UriMatchType.Exact,
  UriMatchType.RegularExpression,
  UriMatchType.Never,
] as const;
const fieldTypes = [FieldType.Text, FieldType.Hidden, FieldType.Boolean] as const;
const empty = v.nullish(v.strictTuple([]));
const text = v.nullish(v.string());
const id = v.pipe(v.string(), v.nonEmpty());
const date = v.pipe(v.string(), v.isoTimestamp());
const common = {
  id: v.nullish(id),
  name: v.string(),
  notes: text,
  favorite: v.optional(v.boolean(), false),
  folderId: v.nullish(id),
  organizationId: v.nullish(v.null()),
  collectionIds: empty,
  attachments: empty,
  reprompt: v.nullish(v.literal(0)),
  creationDate: v.nullish(date),
  revisionDate: v.nullish(date),
  deletedDate: v.nullish(v.null()),
  archivedDate: v.nullish(v.null()),
  fields: v.nullish(
    v.array(
      v.strictObject({
        name: v.string(),
        value: text,
        type: v.picklist([0, 1, 2]),
        linkedId: v.nullish(v.null()),
      })
    )
  ),
  passwordHistory: v.nullish(v.array(v.strictObject({ password: v.string(), lastUsedDate: date }))),
};
const itemSchema = v.variant("type", [
  v.strictObject({
    ...common,
    type: v.literal(1),
    secureNote: v.nullish(v.null()),
    login: v.strictObject({
      username: text,
      password: text,
      totp: text,
      uris: v.nullish(
        v.array(
          v.strictObject({
            uri: v.string(),
            match: v.nullish(v.picklist([0, 1, 2, 3, 4, 5])),
          })
        )
      ),
      fido2Credentials: v.nullish(v.array(Fido2CredentialSchema)),
      httpAuthenticationEnabled: v.nullish(v.literal(false)),
    }),
  }),
  v.strictObject({
    ...common,
    type: v.literal(2),
    login: v.nullish(v.null()),
    secureNote: v.strictObject({ type: v.optional(v.literal(0)) }),
  }),
  v.strictObject({ ...common, type: v.literal(3), card: CardDetailsSchema }),
  v.strictObject({ ...common, type: v.literal(4), identity: IdentityDetailsSchema }),
  v.strictObject({ ...common, type: v.literal(5), sshKey: SshKeyDetailsSchema }),
]);
const fileSchema = v.strictObject({
  encrypted: v.optional(v.literal(false)),
  folders: v.optional(v.array(v.strictObject({ id, name: v.string() })), []),
  items: v.array(itemSchema),
});

export class BitwardenFormatError extends Error {}

export function parseBitwardenJson(json: string): ItemSnapshot {
  let data: unknown;
  try {
    data = JSON.parse(json.replace(/^\uFEFF/, ""));
  } catch {
    throw new BitwardenFormatError("The file is not valid JSON.");
  }
  if (data && typeof data === "object" && "encrypted" in data && data.encrypted === true) {
    throw new BitwardenFormatError(
      "This is an encrypted Bitwarden file. Select Bitwarden (password-protected JSON) to import it."
    );
  }
  return parseBitwardenData(data);
}

function parseBitwardenData(data: unknown): ItemSnapshot {
  const parsed = v.safeParse(fileSchema, data, { abortEarly: true });
  if (!parsed.success) {
    const path = parsed.issues[0].path;
    const section = path?.at(0)?.key;
    const entry = path?.at(1)?.key;
    const location =
      (section === "items" || section === "folders") && typeof entry === "number"
        ? ` at ${section === "items" ? "item" : "folder"} ${entry + 1}`
        : "";
    if (!location) {
      throw new BitwardenFormatError(
        "Invalid or unsupported Bitwarden data. No items were imported."
      );
    }
    // Valibot marks unknown keys with origin "key". Never include their names.
    const field = path
      ?.slice(2)
      .map(({ key, origin }) =>
        origin === "key" ? "[unknown field]" : typeof key === "number" ? `[${key + 1}]` : `.${key}`
      )
      .join("")
      .replace(/^\./, "");
    const detail = field ? ` (${field})` : "";
    throw new BitwardenFormatError(
      `Invalid or unsupported Bitwarden data${location}${detail}. No items were imported.`
    );
  }
  const folderIds = new Map<string, string>();
  const folders = parsed.output.folders.map((folder) => {
    if (folderIds.has(folder.id))
      throw new BitwardenFormatError("The file contains duplicate folder IDs.");
    const id = crypto.randomUUID();
    folderIds.set(folder.id, id);
    return { id, name: folder.name };
  });
  const now = new Date().toISOString();
  const items = parsed.output.items.map((item, index): Secret => {
    const folderId = item.folderId == null ? null : folderIds.get(item.folderId);
    if (folderId === undefined)
      throw new BitwardenFormatError(`Item ${index + 1} refers to a missing folder.`);
    const common = {
      id: crypto.randomUUID(),
      folderId,
      name: item.name,
      notes: item.notes ?? null,
      favorite: item.favorite,
      fields: (item.fields ?? []).map(({ name, value, type }) => ({
        name,
        value: value ?? null,
        type: fieldTypes[type],
      })),
      history: (item.passwordHistory ?? []).map(({ password, lastUsedDate }) => ({
        secret: password,
        changedAt: lastUsedDate,
      })),
      createdAt: item.creationDate ?? item.revisionDate ?? now,
      updatedAt: item.revisionDate ?? item.creationDate ?? now,
    };
    switch (item.type) {
      case 1:
        return {
          ...common,
          kind: "login",
          username: item.login.username ?? null,
          secret: item.login.password ?? null,
          totp: item.login.totp ?? null,
          fido2Credentials: item.login.fido2Credentials?.length
            ? item.login.fido2Credentials
            : undefined,
          uris: (item.login.uris ?? []).map(({ uri, match }) => ({
            uri,
            match: match == null ? null : matches[match],
          })),
        };
      case 2:
        return { ...common, kind: "secureNote", type: 0 };
      case 3:
        return { ...common, kind: "card", card: item.card };
      case 4:
        return { ...common, kind: "identity", identity: item.identity };
      default:
        return { ...common, kind: "sshKey", sshKey: item.sshKey };
    }
  });
  try {
    return validateItemSnapshot({ items, folders });
  } catch {
    throw new BitwardenFormatError(
      "The file contains an invalid item or folder, such as a blank name or URI. No items were imported."
    );
  }
}

function encodeItemDetails(item: Secret) {
  switch (item.kind) {
    case "login":
      return {
        type: 1,
        login: {
          username: item.username ?? null,
          password: item.secret ?? null,
          totp: item.totp ?? null,
          fido2Credentials: item.fido2Credentials,
          uris: item.uris.map(({ uri, match }) => ({
            uri,
            match: match == null ? null : matches.indexOf(match),
          })),
        },
      };
    case "secureNote":
      return { type: 2, secureNote: { type: item.type } };
    case "card":
      return { type: 3, card: item.card };
    case "identity":
      return { type: 4, identity: item.identity };
    case "sshKey":
      return { type: 5, sshKey: item.sshKey };
  }
}

export function encodeBitwardenJson(snapshot: ItemSnapshot): string {
  const { folders } = snapshot;
  const items = snapshot.items.filter((item) => item.deletedAt === undefined);

  return JSON.stringify(
    {
      encrypted: false,
      folders,
      items: items.map((item) => ({
        id: item.id,
        organizationId: null,
        folderId: item.folderId ?? null,
        ...encodeItemDetails(item),
        name: item.name,
        notes: item.notes ?? null,
        favorite: item.favorite,
        reprompt: 0,
        creationDate: item.createdAt,
        revisionDate: item.updatedAt,
        fields: item.fields.map(({ name, value, type }) => ({
          name,
          value,
          type: fieldTypes.indexOf(type),
        })),
        passwordHistory: item.history.map(({ secret, changedAt }) => ({
          password: secret,
          lastUsedDate: changedAt,
        })),
      })),
    },
    null,
    2
  );
}

const csvHeader = [
  "folder",
  "favorite",
  "type",
  "name",
  "notes",
  "fields",
  "reprompt",
  "archivedDate",
  "login_uri",
  "login_username",
  "login_password",
  "login_totp",
];
const olderCsvHeader = csvHeader.filter((name) => name !== "archivedDate");

function invalidCsv(row: number, reason: string): never {
  throw new BitwardenFormatError(`Bitwarden CSV row ${row}: ${reason} No items were imported.`);
}

function readCsv(input: string, fail: (row: number) => never): string[][] {
  const rows: string[][] = [];
  const unquoted = /[^",\r\n]*/y;
  let offset = 0;
  while (offset < input.length) {
    const row: string[] = [];
    for (;;) {
      if (input[offset] === '"') {
        const parts: string[] = [];
        for (;;) {
          const end = input.indexOf('"', ++offset);
          if (end < 0) fail(rows.length + 1);
          parts.push(input.slice(offset, end));
          offset = end + 1;
          if (input[offset] !== '"') break;
        }
        row.push(parts.join('"'));
      } else {
        unquoted.lastIndex = offset;
        const value = unquoted.exec(input)?.[0] ?? "";
        row.push(value);
        offset += value.length;
      }
      const separator = input[offset++];
      if (separator === ",") continue;
      if (separator !== undefined && separator !== "\r" && separator !== "\n")
        fail(rows.length + 1);
      if (separator === "\r" && input[offset] === "\n") offset++;
      break;
    }
    rows.push(row);
  }
  return rows;
}

export function parseBitwardenCsv(csv: string): ItemSnapshot {
  const rows = readCsv(csv.replace(/^\uFEFF/, ""), (row) =>
    invalidCsv(row, "Check the CSV quoting.")
  );
  const header = rows.shift();
  const columns = header?.length === csvHeader.length ? csvHeader : olderCsvHeader;
  if (header?.length !== columns.length || columns.some((name, index) => header[index] !== name)) {
    invalidCsv(1, "Use the header from a personal Bitwarden CSV export.");
  }
  const folders = new Map<string, { id: string; name: string }>();
  const items = rows.flatMap((row, index) => {
    const fail = (reason: string) => invalidCsv(index + 2, reason);
    if (row.length === 1 && row[0] === "") return [];
    // Bitwarden's minimal custom CSV example omits the final empty TOTP cell.
    if (
      row.length !== columns.length &&
      !(columns === olderCsvHeader && row.length === columns.length - 1)
    )
      fail("Check the number of columns.");
    const cells = Object.fromEntries(columns.map((column, i) => [column, row[i] ?? ""]));
    const {
      folder = "",
      favorite,
      type,
      name,
      notes,
      fields,
      reprompt,
      archivedDate,
      login_uri,
      login_username,
      login_password,
      login_totp,
    } = cells;
    if (
      (type !== "login" && type !== "note") ||
      (favorite !== "" && favorite !== "0" && favorite !== "1") ||
      (reprompt !== "" && reprompt !== "0") ||
      archivedDate ||
      (type === "note" && (login_uri || login_username || login_password || login_totp))
    )
      fail(
        "Only personal logins and secure notes without archive or password reprompt are supported."
      );
    const customFields = fields
      ? fields.split(/\r\n|\r|\n/).map((line) => {
          const delimiter = line.lastIndexOf(": ");
          if (delimiter < 0) fail("Use 'name: value' for each custom field.");
          return {
            name: line.slice(0, delimiter),
            value: line.slice(delimiter + 2) || null,
            type: 0,
          };
        })
      : [];
    const uriRows = login_uri ? readCsv(login_uri, () => fail("Check the login URI list.")) : [];
    if (uriRows.length > 1) fail("Keep login URIs on a single CSV record.");
    if (folder && !folders.has(folder)) folders.set(folder, { id: folder, name: folder });
    return [
      {
        folderId: folder || null,
        name,
        notes: notes || null,
        favorite: favorite === "1",
        fields: customFields,
        ...(type === "login"
          ? {
              type: 1,
              login: {
                username: login_username || null,
                password: login_password || null,
                totp: login_totp || null,
                uris: (uriRows[0] ?? []).map((uri) => ({ uri })),
              },
            }
          : { type: 2, secureNote: {} }),
      },
    ];
  });
  return parseBitwardenData({ folders: [...folders.values()], items });
}

function csvCell(value: string): string {
  return /[",\r\n]/.test(value) ? `"${value.replaceAll('"', '""')}"` : value;
}

export function encodeBitwardenCsv(snapshot: ItemSnapshot): string {
  const { folders } = snapshot;
  const items = snapshot.items.filter((item) => item.deletedAt === undefined);
  const folderNames = new Map(folders.map(({ id, name }) => [id, name]));
  const usedFolders = new Set(items.map(({ folderId }) => folderId));
  const fail = (reason: string): never => {
    throw new BitwardenFormatError(`${reason} Use Bitwarden JSON instead.`);
  };
  // Check one rule at a time for all items. The reason must not depend on the item order.
  if (items.some(({ kind }) => kind !== "login" && kind !== "secureNote"))
    fail("Bitwarden CSV supports only logins and secure notes.");
  const logins = items.filter((item) => item.kind === "login");
  if (items.some(({ folderId }) => folderId != null && !folderNames.has(folderId)))
    fail("An item refers to a missing folder.");
  if (items.some(({ history }) => history.length))
    fail("Bitwarden CSV cannot keep password history.");
  if (
    items.some(({ fields }) =>
      fields.some(
        ({ name, type, value }) =>
          type !== FieldType.Text ||
          /[\r\n]/.test(name) ||
          value === "" ||
          (value != null && /\r|\n|: /.test(value))
      )
    )
  )
    fail("Bitwarden CSV cannot keep these custom fields without changing them.");
  if (logins.some(({ fido2Credentials }) => fido2Credentials?.length))
    fail("Bitwarden CSV cannot keep passkeys.");
  if (
    logins.some(({ uris }) =>
      uris.some(
        ({ uri, match }) =>
          match != null ||
          uri !== uri.trim() ||
          uri.length > 1000 ||
          /[\r\n]/.test(uri) ||
          (!uri.includes("://") && uri.includes("."))
      )
    )
  )
    fail("Bitwarden CSV cannot keep these login URIs or match rules without changing them.");
  if (
    [
      ...items.map(({ notes }) => notes),
      ...logins.flatMap(({ username, secret, totp }) => [username, secret, totp]),
    ].some((value) => value != null && !value.trim())
  )
    fail("Bitwarden CSV cannot distinguish blank text from missing text.");
  const rows = items.map((item) => {
    const login = item.kind === "login" ? item : null;
    return [
      item.folderId == null ? "" : (folderNames.get(item.folderId) ?? ""),
      item.favorite ? "1" : "",
      login ? "login" : "note",
      item.name,
      item.notes ?? "",
      item.fields.map(({ name, value }) => `${name}: ${value ?? ""}`).join("\n"),
      "0",
      "",
      login?.uris.map(({ uri }) => csvCell(uri)).join(",") ?? "",
      login?.username ?? "",
      login?.secret ?? "",
      login?.totp ?? "",
    ];
  });
  if (rows.some((row) => row.some((cell) => cell.includes("\r"))))
    fail("Bitwarden CSV import changes carriage returns to line feeds.");
  // Quoting alone does not stop spreadsheet formulas. Prefixing would change vault data.
  if (rows.some((row) => row.some((cell) => /^[=+@\-\t\r]/.test(cell))))
    fail("Bitwarden CSV would contain a cell that a spreadsheet may treat as a formula.");
  if (
    folders.some(
      ({ id, name }) => !usedFolders.has(id) || name.startsWith("/") || name.includes("\\")
    ) ||
    new Set(folderNames.values()).size !== folders.length
  )
    fail("Bitwarden CSV cannot keep empty folders, duplicate folder names, or these folder paths.");
  return [csvHeader, ...rows].map((row) => row.map(csvCell).join(",")).join("\r\n");
}
