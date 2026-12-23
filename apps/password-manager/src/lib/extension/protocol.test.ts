import { describe, expect, it } from "vitest";
import type { Secret } from "$lib/vault/secrets/secret";
import {
  decodeRequest,
  decodeResponse,
  encodeFailure,
  isExtensionPageSender,
  isExtensionSender,
  MAX_MESSAGE_BYTES,
  MessageRefusedError,
} from "./protocol";

const extensionId = "abcdefghijklmnopabcdefghijklmnop";
const extensionOrigin = `chrome-extension://${extensionId}`;
const vaultId = "3f8b0d3c-7f4a-4d4e-9a1c-2b6f5c8d1e0a";
const secretId = "9c1b7a52-3d4e-4f60-8a2b-1c5d7e9f0a3b";
const binding = { vaultId, generation: secretId };
const now = "2026-12-18T12:00:00.000Z";

function secureNote(name: string): Secret {
  return {
    id: secretId,
    kind: "secureNote",
    type: 0,
    name,
    notes: `${name} plaintext`,
    favorite: false,
    fields: [],
    history: [],
    createdAt: now,
    updatedAt: now,
  };
}

const submit = {
  type: "autofill:saveOffer",
  pageUrl: "https://example.test/login",
  actionUrl: "https://example.test/session",
  fields: {
    username: { type: "text", id: "user", name: "user", autocomplete: "username" },
    password: { type: "password", id: "pass", name: "pass", autocomplete: "current-password" },
  },
  username: "fixture-user",
  password: "fixture-password",
};
const confirm = {
  type: "autofill:saveConfirm",
  pageUrl: submit.pageUrl,
  token: secretId,
  choice: null,
};

/** One valid message per request kind, so a valid form is covered. */
const validRequests: Array<{ name: string; message: unknown }> = [
  { name: "save offer", message: submit },
  { name: "save confirmation", message: confirm },
  { name: "save resume", message: { type: "autofill:saveResume", pageUrl: submit.pageUrl } },
  { name: "session status", message: { type: "session:status" } },
  { name: "session activity", message: { type: "session:activity", binding } },
  { name: "popup matches", message: { type: "popup:matches", binding } },
  { name: "popup fill", message: { type: "popup:fill", binding, itemId: secretId } },
  {
    name: "vault create",
    message: { type: "vault:create", password: "master password", name: "Local vault" },
  },
  {
    name: "vault unlock",
    message: { type: "vault:unlock", password: "master password", vaultId },
  },
  { name: "vault lock", message: { type: "vault:lock" } },
  {
    name: "vault prepare restore",
    message: { type: "vault:prepareRestore", password: "backup password", backup: "{}" },
  },
  { name: "vault restore", message: { type: "vault:restore" } },
  { name: "vault snapshot", message: { type: "vault:snapshot", binding } },
  {
    name: "vault mutate",
    message: { type: "vault:mutate", binding, mutation: { upsert: [secureNote("Note")] } },
  },
  { name: "vault load secrets", message: { type: "vault:loadSecrets", binding } },
  { name: "vault load folders", message: { type: "vault:loadFolders", binding } },
  {
    name: "vault decrypt secret",
    message: { type: "vault:decryptSecret", binding, secret: secureNote("Note") },
  },
  {
    name: "vault store secret",
    message: { type: "vault:encryptAndStore", binding, plaintext: "secret json" },
  },
  { name: "vault delete secret", message: { type: "vault:deleteSecret", binding, id: secretId } },
  { name: "vault create folder", message: { type: "vault:createFolder", binding, name: "Work" } },
  {
    name: "vault rename folder",
    message: { type: "vault:renameFolder", binding, folderId: secretId, name: "Home" },
  },
  {
    name: "vault move items",
    message: { type: "vault:moveItems", binding, itemIds: [secretId], folderId: null },
  },
  {
    name: "vault delete folder",
    message: { type: "vault:deleteFolder", binding, folderId: secretId },
  },
  {
    name: "vault wrap key",
    message: { type: "vault:wrapVaultKey", binding, memberPublicKey: "public key" },
  },
  {
    name: "vault master password confirmation",
    message: { type: "vault:confirmMasterPassword", binding, password: "master password" },
  },
  { name: "vault export backup", message: { type: "vault:exportBackup", binding } },
  { name: "vault load lock settings", message: { type: "vault:loadLockSettings", binding } },
  {
    name: "vault save lock settings",
    message: { type: "vault:saveLockSettings", binding, settings: { timeoutMinutes: 15 } },
  },
  {
    name: "vault rewrap master password",
    message: {
      type: "vault:rewrapMasterPassword",
      binding,
      currentPassword: "old",
      newPassword: "new",
    },
  },
  { name: "vault invalidate snapshot", message: { type: "vault:invalidateItemsCache", binding } },
];

const refusedRequests: Array<{ name: string; message: unknown }> = [
  { name: "vault snapshot without a binding", message: { type: "vault:snapshot" } },
  {
    name: "master password confirmation without a binding",
    message: { type: "vault:confirmMasterPassword", password: "master password" },
  },
  {
    name: "master password confirmation with an empty password",
    message: { type: "vault:confirmMasterPassword", binding, password: "" },
  },
  {
    name: "popup matches with a caller-supplied tab",
    message: { type: "popup:matches", binding, tabId: 1 },
  },
  {
    name: "popup matches with a caller-supplied URL",
    message: { type: "popup:matches", binding, pageUrl: submit.pageUrl },
  },
  {
    name: "popup fill with a caller-supplied URL",
    message: { type: "popup:fill", itemId: secretId, binding, pageUrl: submit.pageUrl },
  },
  {
    name: "save offer without user field",
    message: { ...submit, fields: { ...submit.fields, username: null } },
  },
  {
    name: "save offer without password field",
    message: { ...submit, fields: { ...submit.fields, password: submit.fields.username } },
  },
  { name: "oversized submitted password", message: { ...submit, password: "x".repeat(4097) } },
  {
    name: "save confirmation carrying credentials",
    message: { ...confirm, password: submit.password },
  },
  { name: "no message", message: undefined },
  { name: "no type", message: { password: "master password", name: "Local vault" } },
  { name: "unknown type", message: { type: "vault:signIn" } },
  { name: "unknown kind", message: { type: "session:restore" } },
  { name: "retired type", message: { type: "vault:deleteVault", id: vaultId } },
  { name: "missing password", message: { type: "vault:unlock", vaultId } },
  { name: "empty password", message: { type: "vault:unlock", password: "", vaultId } },
  { name: "wrong password type", message: { type: "vault:unlock", password: 5, vaultId } },
  {
    name: "wrong identifier form",
    message: { type: "vault:unlock", password: "master", vaultId: "1" },
  },
  {
    name: "wrong lock setting",
    message: { type: "vault:saveLockSettings", binding, settings: { timeoutMinutes: 2 } },
  },
  {
    name: "unknown lock field",
    message: { type: "vault:saveLockSettings", binding, settings: { minutes: 5 } },
  },
  { name: "unknown field", message: { type: "vault:lock", tabId: 3 } },
  { name: "unknown vault field", message: { type: "vault:snapshot", vaultId } },
  {
    name: "wrong secret form",
    message: { type: "vault:decryptSecret", secret: { kind: "login" } },
  },
  {
    name: "malformed mutation",
    message: {
      type: "vault:mutate",
      binding,
      mutation: { upsert: [{ id: secretId, kind: "login" }] },
    },
  },
  {
    name: "oversized message",
    message: { type: "vault:create", password: "x".repeat(MAX_MESSAGE_BYTES), name: "Large" },
  },
];

describe("request messages", () => {
  it.each(validRequests)("accepts a valid $name message", ({ message }) => {
    expect(decodeRequest(message)).toEqual(message);
  });

  it.each(refusedRequests)("refuses a $name message", ({ message }) => {
    expect(() => decodeRequest(message)).toThrow(MessageRefusedError);
  });
});

describe("sender identity", () => {
  it("accepts a message from this extension", () => {
    expect(
      isExtensionSender({ id: extensionId, url: `${extensionOrigin}/index.html` }, extensionId)
    ).toBe(true);
    expect(
      isExtensionSender(
        { id: extensionId, url: "http://fixture.invalid/login", tab: {} },
        extensionId
      )
    ).toBe(true);
  });

  it("refuses a message from a sender outside the extension", () => {
    expect(isExtensionSender({}, extensionId)).toBe(false);
    expect(isExtensionSender({ id: "other extension id" }, extensionId)).toBe(false);
  });

  it("accepts a page sender only from the extension origin", () => {
    expect(
      isExtensionPageSender({ id: extensionId, url: `${extensionOrigin}/index.html` }, extensionId)
    ).toBe(true);
    expect(
      isExtensionPageSender(
        { id: extensionId, url: `${extensionOrigin}/background.js` },
        extensionId
      )
    ).toBe(true);
    expect(
      isExtensionPageSender({ id: extensionId, url: "http://fixture.invalid/login" }, extensionId)
    ).toBe(false);
    expect(isExtensionPageSender({}, extensionId)).toBe(false);
  });
});

describe("response messages", () => {
  const validResponses: Array<{ name: string; message: unknown }> = [
    { name: "session activity", message: { type: "session:activity", unlocked: false } },
    { name: "popup fill", message: { type: "popup:fill" } },
    {
      name: "popup match summaries",
      message: { type: "popup:matches", items: [{ id: secretId, name: "Login", username: null }] },
    },
    {
      name: "session status",
      message: {
        type: "session:status",
        generation: secretId,
        vaults: [
          { id: vaultId, label: "Local vault", status: "ready", databaseName: "password-manager" },
        ],
        unlocked: null,
        lockSettings: null,
      },
    },
    {
      name: "item snapshot",
      message: { type: "vault:snapshot", items: [secureNote("Note")], folders: [] },
    },
    {
      name: "plaintext secret",
      message: { type: "vault:decryptSecret", plaintext: "secret json" },
    },
    {
      name: "stored secret",
      message: { type: "vault:encryptAndStore", secret: secureNote("Note") },
    },
    {
      name: "created folder",
      message: { type: "vault:createFolder", folder: { id: secretId, name: "Work" } },
    },
    {
      name: "lock settings",
      message: { type: "vault:loadLockSettings", settings: { timeoutMinutes: 5 } },
    },
    {
      name: "saved lock settings",
      message: { type: "vault:saveLockSettings", settings: { timeoutMinutes: 5 }, applied: true },
    },
    {
      name: "superseded lock settings",
      message: { type: "vault:saveLockSettings", settings: { timeoutMinutes: 5 }, applied: false },
    },
    {
      name: "empty result",
      message: {
        type: "vault:lock",
        generation: secretId,
        vaults: [],
        unlocked: null,
        lockSettings: null,
      },
    },
    {
      name: "validated backup",
      message: {
        type: "vault:prepareRestore",
        id: vaultId,
        label: "Restored vault",
        recordCount: 3,
      },
    },
    {
      name: "restored vault",
      message: {
        type: "vault:restore",
        generation: secretId,
        vaults: [
          {
            id: vaultId,
            label: "Restored vault",
            status: "ready",
            databaseName: "password-manager",
          },
        ],
        unlocked: null,
        lockSettings: null,
        restored: {
          id: vaultId,
          label: "Restored vault",
          status: "ready",
          databaseName: "password-manager",
        },
      },
    },
    { name: "failure", message: { ok: false, error: "The vault is locked." } },
  ];

  it.each(validResponses)("accepts a valid $name answer", ({ message }) => {
    expect(decodeResponse(message)).toEqual(message);
  });

  it("refuses a popup match summary with a password", () => {
    expect(() =>
      decodeResponse({
        type: "popup:matches",
        items: [{ id: secretId, name: "Login", username: null, password: "secret" }],
      })
    ).toThrow(MessageRefusedError);
  });

  it("refuses an answer with an unknown type", () => {
    expect(() => decodeResponse({ type: "vault:unknown", items: [], folders: [] })).toThrow(
      MessageRefusedError
    );
  });

  it("refuses an answer that carries no result", () => {
    expect(() => decodeResponse({ type: "vault:snapshot" })).toThrow(MessageRefusedError);
  });

  it("refuses an answer that adds a field", () => {
    expect(() =>
      decodeResponse({ type: "vault:loadLockSettings", settings: { timeoutMinutes: 5 }, vaultId })
    ).toThrow(MessageRefusedError);
  });

  it("refuses an oversized answer", () => {
    const message = { type: "vault:exportBackup", backup: "x".repeat(MAX_MESSAGE_BYTES + 1) };
    expect(() => decodeResponse(message)).toThrow(MessageRefusedError);
  });
});

describe("failure answers", () => {
  it("carries the error message and no vault data", () => {
    expect(
      encodeFailure(new Error("Wrong password or damaged User identity private key."))
    ).toEqual({
      ok: false,
      error: "Wrong password or damaged User identity private key.",
    });
  });

  it("refuses a value that is not an error", () => {
    expect(encodeFailure("secret plaintext")).toEqual({ ok: false, error: MessageRefusedError });
  });
});
