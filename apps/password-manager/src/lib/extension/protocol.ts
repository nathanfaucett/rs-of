import * as v from "valibot";
import { FolderSchema } from "$lib/vault/folder";
import { LockSettingsSchema } from "$lib/vault/lock";
import { SecretSchema } from "$lib/vault/secrets/secret";

/**
 * The extension message protocol. The background service worker owns every vault
 * database, so the popup and the content script send requests and read answers.
 * Every message is validated at both ends. An unknown message, an oversized
 * message, and a message from a sender outside the extension are refused.
 */

/**
 * One message carries at most an encrypted backup, which a vault restore sends.
 * A larger message is refused before it is parsed.
 */
export const MAX_MESSAGE_BYTES = 20 * 1024 * 1024;

export const StaleSessionError = "Vault session changed.";

export const MessageRefusedError = "The extension refused this message.";

/** Chrome reports the sender of a message. Only these fields are read here. */
export interface MessageSenderLike {
  /** The extension that receives the message. Undefined for a sender outside any extension. */
  id?: string;
  /** The page, frame, or extension page that sent the message. */
  url?: string;
  /** Set when the sender is a content script of a tab. */
  tab?: { id?: number; url?: string; pendingUrl?: string };
  frameId?: number;
  origin?: string;
}

const uuid = () => v.pipe(v.string(), v.uuid());
const vaultIdentity = v.strictObject({
  id: uuid(),
  label: v.pipe(v.string(), v.minLength(1)),
  status: v.literal("ready"),
  databaseName: v.pipe(v.string(), v.minLength(1)),
  subject: v.optional(v.pipe(v.string(), v.minLength(1))),
});
export type VaultIdentityMessage = v.InferOutput<typeof vaultIdentity>;

const secret = SecretSchema;
const folder = FolderSchema;
const lockSettings = LockSettingsSchema;

const itemMutation = v.strictObject({
  expectedItems: v.optional(v.array(v.strictObject({ id: uuid(), record: v.nullable(secret) }))),
  upsert: v.optional(v.array(secret)),
  deleteIds: v.optional(v.array(uuid())),
  folders: v.optional(v.array(folder)),
  deleteFolderIds: v.optional(v.array(uuid())),
});

const itemSnapshot = v.strictObject({
  items: v.array(secret),
  folders: v.array(folder),
});
const binding = v.strictObject({ generation: uuid(), vaultId: uuid() });
export type SessionBinding = v.InferOutput<typeof binding>;

const sessionStatus = v.strictObject({
  generation: uuid(),
  vaults: v.array(vaultIdentity),
  unlocked: v.nullable(vaultIdentity),
  lockSettings: v.nullable(lockSettings),
});

const pageUrl = v.pipe(v.string(), v.maxLength(8192));
const fieldText = v.pipe(v.string(), v.maxLength(256));
const field = v.strictObject({
  type: v.picklist(["text", "email", "tel", "password"]),
  name: fieldText,
  id: fieldText,
  autocomplete: fieldText,
});
const fields = v.strictObject({ username: v.nullable(field), password: field });
const summary = v.strictObject({ id: uuid(), name: v.string(), username: v.nullable(v.string()) });

export const SaveOfferLifetimeMs = 30_000;
const saveText = (max: number) => v.pipe(v.string(), v.minLength(1), v.maxLength(max));
const submittedFields = v.pipe(
  v.strictObject({ username: field, password: field }),
  v.check(({ username, password }) => username.type !== "password" && password.type === "password")
);
const SaveOfferSchema = v.variant("kind", [
  v.strictObject({ kind: v.literal("new"), token: uuid(), folders: v.array(folder) }),
  v.strictObject({ kind: v.literal("update"), token: uuid() }),
]);

const requestSchemas = [
  v.strictObject({ type: v.literal("sync:status") }),
  v.strictObject({ type: v.literal("sync:wake") }),
  v.strictObject({ type: v.literal("sync:signin"), node: v.pipe(v.string(), v.maxLength(2048)) }),
  v.strictObject({ type: v.literal("sync:callback"), url: v.pipe(v.string(), v.maxLength(8192)) }),
  v.strictObject({ type: v.literal("sync:signout") }),
  v.strictObject({
    type: v.literal("autofill:saveOffer"),
    pageUrl,
    actionUrl: pageUrl,
    fields: submittedFields,
    username: saveText(1024),
    password: saveText(4096),
  }),
  v.strictObject({
    type: v.literal("autofill:saveConfirm"),
    pageUrl,
    token: uuid(),
    choice: v.nullable(v.strictObject({ name: saveText(256), folderId: v.nullable(uuid()) })),
  }),
  v.strictObject({ type: v.literal("autofill:saveDiscard"), pageUrl, token: uuid() }),
  v.strictObject({ type: v.literal("autofill:saveResume"), pageUrl }),
  v.strictObject({ type: v.literal("autofill:matches"), pageUrl, fields: v.nullable(fields) }),
  v.strictObject({ type: v.literal("autofill:openUnlock"), pageUrl }),
  v.strictObject({
    type: v.literal("autofill:fill"),
    pageUrl,
    fields,
    itemId: uuid(),
    quick: v.optional(v.literal(true)),
    generation: uuid(),
  }),
  v.strictObject({ type: v.literal("popup:matches"), binding }),
  v.strictObject({ type: v.literal("popup:fill"), binding, itemId: uuid() }),
  v.strictObject({ type: v.literal("session:activity"), binding }),
  v.strictObject({ type: v.literal("session:status") }),
  v.strictObject({
    type: v.literal("vault:create"),
    password: v.pipe(v.string(), v.minLength(1)),
    name: v.pipe(v.string(), v.minLength(1)),
  }),
  v.strictObject({
    type: v.literal("vault:unlock"),
    password: v.pipe(v.string(), v.minLength(1)),
    vaultId: uuid(),
  }),
  v.strictObject({ type: v.literal("vault:lock") }),
  v.strictObject({
    type: v.literal("vault:prepareRestore"),
    password: v.pipe(v.string(), v.minLength(1)),
    backup: v.pipe(v.string(), v.minLength(1)),
  }),
  v.strictObject({ type: v.literal("vault:restore") }),
  v.strictObject({ type: v.literal("vault:snapshot"), binding }),
  v.strictObject({ type: v.literal("vault:mutate"), binding, mutation: itemMutation }),
  v.strictObject({ type: v.literal("vault:loadSecrets"), binding }),
  v.strictObject({ type: v.literal("vault:loadFolders"), binding }),
  v.strictObject({ type: v.literal("vault:decryptSecret"), binding, secret }),
  v.strictObject({ type: v.literal("vault:encryptAndStore"), binding, plaintext: v.string() }),
  v.strictObject({ type: v.literal("vault:deleteSecret"), binding, id: uuid() }),
  v.strictObject({
    type: v.literal("vault:createFolder"),
    binding,
    name: v.pipe(v.string(), v.minLength(1)),
  }),
  v.strictObject({
    type: v.literal("vault:renameFolder"),
    binding,
    folderId: uuid(),
    name: v.pipe(v.string(), v.minLength(1)),
  }),
  v.strictObject({
    type: v.literal("vault:moveItems"),
    binding,
    itemIds: v.array(uuid()),
    folderId: v.nullable(uuid()),
  }),
  v.strictObject({ type: v.literal("vault:deleteFolder"), binding, folderId: uuid() }),
  v.strictObject({
    type: v.literal("vault:wrapVaultKey"),
    binding,
    memberPublicKey: v.pipe(v.string(), v.minLength(1)),
  }),
  v.strictObject({
    type: v.literal("vault:confirmMasterPassword"),
    binding,
    password: v.pipe(v.string(), v.minLength(1)),
  }),
  v.strictObject({ type: v.literal("vault:exportBackup"), binding }),
  v.strictObject({ type: v.literal("vault:loadLockSettings"), binding }),
  v.strictObject({ type: v.literal("vault:saveLockSettings"), binding, settings: lockSettings }),
  v.strictObject({
    type: v.literal("vault:rewrapMasterPassword"),
    binding,
    currentPassword: v.pipe(v.string(), v.minLength(1)),
    newPassword: v.pipe(v.string(), v.minLength(1)),
  }),
  v.strictObject({ type: v.literal("vault:invalidateItemsCache"), binding }),
] as const;

export const RequestSchema = v.variant("type", requestSchemas);
export type ExtensionRequest = v.InferOutput<typeof RequestSchema>;
export type BoundRequest = Extract<ExtensionRequest, { binding: SessionBinding }>;

/** One-way messages from the worker to every extension surface. */
export const NoticeSchema = v.variant("type", [
  v.strictObject({ type: v.literal("session:changed") }),
  v.strictObject({ type: v.literal("sync:changed") }),
]);
export type ExtensionNotice = v.InferOutput<typeof NoticeSchema>;

export const TabInvalidationSchema = v.strictObject({ type: v.literal("page:invalidate") });

export const PageActionSchema = v.variant("type", [
  v.strictObject({ type: v.literal("page:fill"), pageUrl, itemId: uuid(), generation: uuid() }),
  v.strictObject({ type: v.literal("page:menu"), pageUrl }),
  v.strictObject({
    type: v.literal("page:generate"),
    pageUrl,
    target: v.picklist(["focused", "context"]),
  }),
]);
export type PageAction = v.InferOutput<typeof PageActionSchema>;

const responseSchemas = [
  v.strictObject({
    type: v.literal("sync:status"),
    signedIn: v.boolean(),
    statuses: v.record(v.string(), v.string()),
    errors: v.record(v.string(), v.string()),
  }),
  v.strictObject({ type: v.literal("sync:wake") }),
  v.strictObject({ type: v.literal("sync:signin") }),
  v.strictObject({ type: v.literal("sync:callback") }),
  v.strictObject({ type: v.literal("sync:signout") }),
  v.strictObject({ type: v.literal("popup:matches"), items: v.array(summary) }),
  v.strictObject({ type: v.literal("popup:fill") }),
  v.strictObject({ type: v.literal("session:activity"), unlocked: v.boolean() }),
  v.strictObject({ type: v.literal("autofill:saveOffer"), offer: v.nullable(SaveOfferSchema) }),
  v.strictObject({
    type: v.literal("autofill:saveResume"),
    resumed: v.nullable(
      v.strictObject({
        offer: SaveOfferSchema,
        username: saveText(1024),
        expiresAt: v.number(),
      })
    ),
  }),
  v.strictObject({ type: v.literal("autofill:saveConfirm") }),
  v.strictObject({ type: v.literal("autofill:saveDiscard") }),
  v.strictObject({ type: v.literal("autofill:openUnlock") }),
  v.strictObject({
    type: v.literal("autofill:matches"),
    locked: v.boolean(),
    generation: uuid(),
    items: v.array(summary),
  }),
  v.strictObject({
    type: v.literal("autofill:fill"),
    credentials: v.strictObject({ username: v.nullable(v.string()), password: v.string() }),
  }),
  v.strictObject({ type: v.literal("session:status"), ...sessionStatus.entries }),
  v.strictObject({ type: v.literal("vault:create"), ...sessionStatus.entries }),
  v.strictObject({ type: v.literal("vault:unlock"), ...sessionStatus.entries }),
  v.strictObject({ type: v.literal("vault:lock"), ...sessionStatus.entries }),
  v.strictObject({
    type: v.literal("vault:prepareRestore"),
    id: uuid(),
    label: v.pipe(v.string(), v.minLength(1)),
    recordCount: v.number(),
  }),
  v.strictObject({
    type: v.literal("vault:restore"),
    ...sessionStatus.entries,
    restored: vaultIdentity,
  }),
  v.strictObject({ type: v.literal("vault:snapshot"), ...itemSnapshot.entries }),
  v.strictObject({ type: v.literal("vault:mutate"), ...itemSnapshot.entries }),
  v.strictObject({ type: v.literal("vault:loadSecrets"), secrets: v.array(secret) }),
  v.strictObject({ type: v.literal("vault:loadFolders"), folders: v.array(folder) }),
  v.strictObject({ type: v.literal("vault:decryptSecret"), plaintext: v.string() }),
  v.strictObject({ type: v.literal("vault:encryptAndStore"), secret }),
  v.strictObject({ type: v.literal("vault:deleteSecret") }),
  v.strictObject({ type: v.literal("vault:createFolder"), folder }),
  v.strictObject({ type: v.literal("vault:renameFolder") }),
  v.strictObject({ type: v.literal("vault:moveItems") }),
  v.strictObject({ type: v.literal("vault:deleteFolder") }),
  v.strictObject({ type: v.literal("vault:wrapVaultKey"), wrappedKey: v.string() }),
  v.strictObject({ type: v.literal("vault:confirmMasterPassword") }),
  v.strictObject({ type: v.literal("vault:exportBackup"), backup: v.string() }),
  v.strictObject({ type: v.literal("vault:loadLockSettings"), settings: lockSettings }),
  v.strictObject({
    type: v.literal("vault:saveLockSettings"),
    settings: lockSettings,
    applied: v.boolean(),
  }),
  v.strictObject({ type: v.literal("vault:rewrapMasterPassword") }),
  v.strictObject({ type: v.literal("vault:invalidateItemsCache") }),
] as const;

/** The answer to one request. A failure carries a message and never vault data. */
export const ResponseSchema = v.union([
  v.variant("type", responseSchemas),
  v.strictObject({ ok: v.literal(false), error: v.pipe(v.string(), v.minLength(1)) }),
]);
export type ExtensionResponse = v.InferOutput<typeof ResponseSchema>;
export type ResponseFailure = Extract<ExtensionResponse, { ok: false }>;
export type ResponsePayload<T extends ExtensionRequest["type"]> = Extract<
  ExtensionResponse,
  { type: T }
>;

export function isExtensionSender(sender: MessageSenderLike, extensionId: string): boolean {
  return sender.id === extensionId;
}

/** True for an extension page or the worker. False for a content script or a web page. */
export function isExtensionPageSender(sender: MessageSenderLike, extensionId: string): boolean {
  return sender.url?.startsWith(`chrome-extension://${extensionId}/`) ?? false;
}

/**
 * Validates one request message and returns it. The size is checked before
 * parsing, so a large message is refused without reading its fields. Every
 * refusal reports the same text, so a sender learns nothing about the schema.
 */
export function decodeRequest(message: unknown): ExtensionRequest {
  refuseOversized(message);
  return parseOrRefuse(RequestSchema, message);
}

export function decodeNotice(message: unknown): ExtensionNotice {
  return v.parse(NoticeSchema, message);
}

export function decodeResponse(message: unknown): ExtensionResponse {
  refuseOversized(message);
  return parseOrRefuse(ResponseSchema, message);
}

/** Wraps a failure for the wire, with no vault data and no stack text. */
export function encodeFailure(error: unknown): ExtensionResponse {
  if (error instanceof Error && error.message) return { ok: false, error: error.message };
  return { ok: false, error: MessageRefusedError };
}

function parseOrRefuse<TSchema extends v.GenericSchema>(
  schema: TSchema,
  message: unknown
): v.InferOutput<TSchema> {
  try {
    return v.parse(schema, message);
  } catch {
    throw new Error(MessageRefusedError);
  }
}

function refuseOversized(message: unknown): void {
  let size: number;
  try {
    size = JSON.stringify(message)?.length ?? 0;
  } catch {
    throw new Error(MessageRefusedError);
  }
  if (size > MAX_MESSAGE_BYTES) throw new Error(MessageRefusedError);
}
