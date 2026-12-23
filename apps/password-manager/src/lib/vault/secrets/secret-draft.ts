import * as v from "valibot";
import {
  CustomFieldSchema,
  type Login,
  LoginSchema,
  type Secret,
  SecretSchema,
  type SecureNote,
} from "./secret";

export type EditableSecret = Secret;
export type EditableKind = EditableSecret["kind"];
type CommonDraft = Pick<Login, "name" | "fields" | "favorite"> & {
  notes: string;
};
export type LoginDraft = CommonDraft &
  Pick<Login, "kind" | "uris"> & {
    secret: string;
    username: string;
  };
export type SecureNoteDraft = CommonDraft & Pick<SecureNote, "kind" | "type">;
type TypedDraft =
  | Pick<Extract<Secret, { kind: "card" }>, "kind" | "card">
  | Pick<Extract<Secret, { kind: "identity" }>, "kind" | "identity">
  | Pick<Extract<Secret, { kind: "sshKey" }>, "kind" | "sshKey">;
export type SecretDraft = LoginDraft | SecureNoteDraft | (CommonDraft & TypedDraft);

export function createSecretDraft(record: Login | null): LoginDraft;
export function createSecretDraft(record: SecureNote): SecureNoteDraft;
export function createSecretDraft(record: EditableSecret | null, kind?: EditableKind): SecretDraft;
export function createSecretDraft(
  record: EditableSecret | null,
  kind: EditableKind = "login"
): SecretDraft {
  const common = {
    name: record?.name ?? "",
    fields: record?.fields.map((field) => ({ ...field })) ?? [],
    notes: record?.notes ?? "",
    favorite: record?.favorite ?? false,
  };
  switch (record?.kind ?? kind) {
    case "secureNote":
      return { ...common, kind: "secureNote", type: 0 };
    case "card":
      return { ...common, kind: "card", card: { ...(record?.kind === "card" && record.card) } };
    case "identity":
      return {
        ...common,
        kind: "identity",
        identity: { ...(record?.kind === "identity" && record.identity) },
      };
    case "sshKey":
      return {
        ...common,
        kind: "sshKey",
        sshKey: record?.kind === "sshKey" ? { ...record.sshKey } : { privateKey: "" },
      };
  }
  const login = record?.kind === "login" ? record : null;
  return {
    ...common,
    kind: "login",
    secret: login?.secret ?? "",
    username: login?.username ?? "",
    uris: login?.uris.map((uri) => ({ ...uri })) ?? [],
  };
}

function customFieldIssue(fields: Secret["fields"], index: number): string | null {
  const field = fields[index];
  if (!field) return null;
  if (field.type !== "boolean" || field.value === "true" || field.value === "false") return null;
  return `Custom field ${index + 1}: Select True or False, change the field type, or remove the field before saving.`;
}

export function constructSecret(
  previous: EditableSecret | null,
  draft: SecretDraft,
  id: string,
  now: string
) {
  const fieldIssue = draft.fields
    .map((_field, index) => customFieldIssue(draft.fields, index))
    .find(Boolean);
  const fields = v.safeParse(
    v.pipe(
      v.array(CustomFieldSchema),
      v.check(() => !fieldIssue, fieldIssue ?? "Invalid custom field.")
    ),
    draft.fields
  );
  if (!fields.success) return { success: false as const, issues: fields.issues };
  const common = {
    ...previous,
    ...draft,
    fields: fields.output,
    id,
    notes: previous && draft.notes === (previous.notes ?? "") ? previous.notes : draft.notes,
    history: previous?.history ?? [],
    createdAt: previous?.createdAt ?? now,
    updatedAt: now,
  };
  if (draft.kind !== "login") return v.safeParse(SecretSchema, common);
  const login = previous?.kind === "login" ? previous : null;
  return v.safeParse(LoginSchema, {
    ...common,
    ...Object.fromEntries(
      (["secret", "username"] as const).map((key) => [
        key,
        login && draft[key] === (login[key] ?? "") ? login[key] : draft[key],
      ])
    ),
    uris: draft.uris.filter(({ uri }) => uri.trim().length > 0),
    history:
      login && login.secret != null && login.secret !== draft.secret
        ? [...login.history, { secret: login.secret, changedAt: now }]
        : (previous?.history ?? []),
  });
}
