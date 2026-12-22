import * as v from "valibot";
import { type ItemSnapshot, validateItemSnapshot } from "../folder";
import { FieldType, type Secret, UriMatchType } from "../secrets/secret";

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
      fido2Credentials: empty,
      httpAuthenticationEnabled: v.nullish(v.literal(false)),
    }),
  }),
  v.strictObject({
    ...common,
    type: v.literal(2),
    login: v.nullish(v.null()),
    secureNote: v.strictObject({ type: v.literal(0) }),
  }),
]);
const fileSchema = v.strictObject({
  encrypted: v.literal(false),
  folders: v.array(v.strictObject({ id, name: v.string() })),
  items: v.array(itemSchema),
});

export class BitwardenFormatError extends Error {}

export function parseBitwardenJson(json: string): ItemSnapshot {
  let data: unknown;
  try {
    data = JSON.parse(json);
  } catch {
    throw new BitwardenFormatError("The file is not valid JSON.");
  }
  if (data && typeof data === "object" && "encrypted" in data && data.encrypted === true) {
    throw new BitwardenFormatError(
      "Encrypted Bitwarden files are not supported. Choose an unencrypted JSON export."
    );
  }
  const parsed = v.safeParse(fileSchema, data, { abortEarly: true });
  if (!parsed.success) {
    const path = parsed.issues[0].path;
    const section = path?.at(0)?.key;
    const entry = path?.at(1)?.key;
    const location =
      (section === "items" || section === "folders") && typeof entry === "number"
        ? ` at ${section === "items" ? "item" : "folder"} ${entry + 1}`
        : "";
    throw new BitwardenFormatError(
      `Invalid or unsupported Bitwarden data${location}. No items were imported.`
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
    return item.type === 1
      ? {
          ...common,
          kind: "login",
          username: item.login.username ?? null,
          secret: item.login.password ?? null,
          totp: item.login.totp ?? null,
          uris: (item.login.uris ?? []).map(({ uri, match }) => ({
            uri,
            match: match == null ? null : matches[match],
          })),
        }
      : { ...common, kind: "secureNote", type: 0 };
  });
  try {
    return validateItemSnapshot({ items, folders });
  } catch {
    throw new BitwardenFormatError(
      "The file contains an invalid item or folder, such as a blank name or URI. No items were imported."
    );
  }
}

export function encodeBitwardenJson({ folders, items }: ItemSnapshot): string {
  if (items.some((item) => item.deletedAt !== undefined)) {
    throw new BitwardenFormatError(
      "Bitwarden export does not include Trash. Restore the items in Trash or use an encrypted backup instead."
    );
  }
  // Bitwarden's JSON importer keeps only the first five password history entries.
  if (items.some((item) => item.history.length > 5)) {
    throw new BitwardenFormatError(
      "Bitwarden import keeps at most five password history entries per item. Use an encrypted backup to keep the full history."
    );
  }
  return JSON.stringify(
    {
      encrypted: false,
      folders,
      items: items.map((item) => ({
        id: item.id,
        organizationId: null,
        folderId: item.folderId ?? null,
        type: item.kind === "login" ? 1 : 2,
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
        ...(item.kind === "login"
          ? {
              login: {
                username: item.username ?? null,
                password: item.secret ?? null,
                totp: item.totp ?? null,
                uris: item.uris.map(({ uri, match }) => ({
                  uri,
                  match: match == null ? null : matches.indexOf(match),
                })),
              },
            }
          : { secureNote: { type: item.type } }),
      })),
    },
    null,
    2
  );
}
