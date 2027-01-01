// @vitest-environment playwright
import * as v from "valibot";
import { assert, describe, expect, it } from "vitest";

import {
  CardDetailsSchema,
  IdentityDetailsSchema,
  LoginSchema,
  SshKeyDetailsSchema,
} from "./secret";
import { constructSecret, createSecretDraft } from "./secret-draft";

const id = "12345678-1234-4234-8234-123456789abc";
const createdAt = "2026-01-01T00:00:00.000Z";
const now = "2026-11-04T00:00:00.000Z";
const record = v.parse(LoginSchema, {
  kind: "login",
  id,
  name: "Login",
  secret: "old password",
  createdAt,
  updatedAt: createdAt,
  uris: [
    { uri: "https://example.com", match: "host" },
    { uri: "https://example.org", match: "exact" },
  ],
  fields: [{ name: "PIN", value: "1234", type: "hidden" }],
});

describe("secret drafts", () => {
  it("does not expose retired authenticator data in the edit draft", () => {
    const draft = createSecretDraft(record);
    expect(draft.username).toBe("");
    expect(draft).not.toHaveProperty("totp");
    expect(draft.uris).toEqual(record.uris);
  });

  it("keeps unsaved URL and custom field edits separate", () => {
    const draft = createSecretDraft(record);
    assert(draft.uris[0]);
    assert(draft.fields[0]);
    draft.uris[0].uri = "changed";
    draft.fields[0].value = "changed";
    draft.uris.pop();
    expect(record.uris).toHaveLength(2);
    assert(record.uris[0]);
    assert(record.fields[0]);
    expect(record.uris[0].uri).toBe("https://example.com");
    expect(record.fields[0].value).toBe("1234");
  });

  it("saves login draft fields without discarding other data or history", () => {
    const draft = createSecretDraft(record);
    draft.username = "user@example.com";
    const stored = { ...record, totp: "test-authenticator-key" };
    draft.secret = "new password";
    draft.uris.push({ uri: "  ", match: "domain" });
    draft.fields.push({ name: "Enabled", value: "false", type: "boolean" });
    draft.notes = "Login notes";
    draft.favorite = true;
    const result = constructSecret(stored, draft, id, now);
    expect(result.success).toBe(true);
    if (!result.success) throw new Error("Expected a valid login");
    expect(result.output).toMatchObject({
      username: draft.username,
      totp: stored.totp,
      secret: draft.secret,
      uris: record.uris,
      fields: draft.fields,
      notes: draft.notes,
      favorite: true,
      createdAt,
      updatedAt: now,
      history: [{ secret: record.secret, changedAt: now }],
    });
    const unchanged = constructSecret(result.output, createSecretDraft(result.output), id, now);
    expect(unchanged.success && unchanged.output.history).toEqual(result.output.history);
  });

  it.each([null, "", "TRUE", "0"])(
    "rejects invalid Boolean %s in new, changed, and unchanged drafts",
    (value) => {
      const draft = createSecretDraft(record);
      draft.fields.push({ name: "Flag", type: "boolean", value });
      expect(constructSecret(record, draft, id, now).success).toBe(false);
      const invalid = {
        ...record,
        fields: [{ name: "Flag", type: "boolean" as const, value }],
      };
      expect(constructSecret(invalid, createSecretDraft(invalid), id, now).success).toBe(false);
      const valid = {
        ...invalid,
        fields: [{ name: "Flag", type: "boolean" as const, value: "true" }],
      };
      const changed = createSecretDraft(valid);
      assert(changed.fields[0]);
      changed.fields[0].value = value;
      expect(constructSecret(valid, changed, id, now).success).toBe(false);
    }
  );

  it("validates strict typed payloads without coercing or trimming their values", () => {
    expect(v.parse(CardDetailsSchema, { expMonth: "01", number: null })).toEqual({
      expMonth: "01",
      number: null,
    });
    expect(v.parse(IdentityDetailsSchema, { ssn: "001", middleName: null })).toEqual({
      ssn: "001",
      middleName: null,
    });
    expect(
      v.parse(SshKeyDetailsSchema, { privateKey: "line 1\nline 2\n", publicKey: null })
    ).toEqual({
      privateKey: "line 1\nline 2\n",
      publicKey: null,
    });
    expect(v.safeParse(CardDetailsSchema, { number: 123 }).success).toBe(false);
    expect(v.safeParse(IdentityDetailsSchema, { unsupported: "value" }).success).toBe(false);
    expect(v.safeParse(SshKeyDetailsSchema, { publicKey: "public-only" }).success).toBe(false);

    const draft = createSecretDraft(null, "sshKey");
    assert(draft.kind === "sshKey");
    draft.name = "Test SSH";
    draft.sshKey.privateKey = " \n\t";
    expect(constructSecret(null, draft, id, now).success).toBe(false);
  });

  it("leaves non-edited nested values intact and isolates unsaved edits", () => {
    const draft = createSecretDraft(null, "card");
    assert(draft.kind === "card");
    draft.name = "Test card";
    draft.card = { number: "0001234", code: null };
    const created = constructSecret(null, draft, id, createdAt);
    assert(created.success && created.output.kind === "card");
    const edited = createSecretDraft(created.output);
    assert(edited.kind === "card");
    edited.card.expMonth = "02";
    expect(created.output.card.expMonth).toBeUndefined();
    expect(constructSecret(created.output, edited, id, now)).toMatchObject({
      success: true,
      output: {
        kind: "card",
        card: { number: "0001234", code: null, expMonth: "02" },
        createdAt,
        updatedAt: now,
      },
    });
  });

  it("rejects missing names and invalid match modes but accepts absent passwords", () => {
    const draft = createSecretDraft(null);
    expect(constructSecret(null, draft, id, now).success).toBe(false);
    draft.name = "Login";
    expect(constructSecret(null, draft, id, now).success).toBe(true);
    draft.secret = "password";
    expect(constructSecret(null, draft, id, now).success).toBe(true);
    const invalid = {
      ...draft,
      uris: [{ uri: "https://example.com", match: "invalid" }],
    };
    expect(constructSecret(null, invalid as typeof draft, id, now).success).toBe(false);
  });
});
