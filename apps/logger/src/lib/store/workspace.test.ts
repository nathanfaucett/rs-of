// @vitest-environment playwright

import type { AppJson } from "@ofsdk/sdk";
import { afterEach, beforeEach, expect, it } from "vitest";
import { app } from "$lib/app";
import {
  accountLabelOf,
  accountScopeOf,
  clearLoggerWorkspaces,
  commitAccountWorkspace,
  defaultLoggerWorkspace,
  planAccountWorkspace,
  readActiveWorkspace,
  workspaceNamesForScope,
} from "./workspace";

const storageBaseUrl = "https://files.example/storage";

const identityA = {
  issuer: "https://node.example/idp",
  subject: "user-a",
  application: "https://logger.example",
};

const identityB = {
  issuer: "https://node.example/idp",
  subject: "user-b",
  application: "https://logger.example",
};

beforeEach(async () => {
  await clearLoggerWorkspaces();
});

afterEach(async () => {
  await clearLoggerWorkspaces();
});

it("defaults to the unclaimed logger workspace before any account claims it", async () => {
  expect(defaultLoggerWorkspace()).toEqual({
    databaseName: "logger.records",
    fileSystemName: "logger.images",
  });
  expect(await readActiveWorkspace()).toEqual({
    databaseName: "logger.records",
    fileSystemName: "logger.images",
  });
});

it("includes storageBaseUrl in account scope", () => {
  const scopeOne = accountScopeOf(identityA, "https://node-a.example/storage");
  const scopeTwo = accountScopeOf(identityA, "https://node-b.example/storage");
  expect(JSON.parse(scopeOne)).toEqual([
    identityA.issuer,
    "https://node-a.example/storage",
    identityA.application,
    identityA.subject,
  ]);
  expect(scopeOne).not.toBe(scopeTwo);
});

it("plans workspace activation without writing until commit", async () => {
  const scopeA = accountScopeOf(identityA, storageBaseUrl);
  const scopeB = accountScopeOf(identityB, storageBaseUrl);
  const namesB = await workspaceNamesForScope(scopeB);
  expect(namesB.databaseName).toMatch(/^logger\.records\.[0-9a-f]{64}$/);
  expect(namesB.fileSystemName).toMatch(/^logger\.images\.[0-9a-f]{64}$/);

  const claimA = await planAccountWorkspace({ scope: scopeA, label: "alice" });
  expect(claimA).toEqual({
    workspace: {
      databaseName: "logger.records",
      fileSystemName: "logger.images",
      account: { scope: scopeA, label: "alice" },
    },
    switched: false,
    changed: true,
  });
  // Uncommitted plan must leave the workspace unclaimed.
  expect(await readActiveWorkspace()).toEqual(defaultLoggerWorkspace());

  await commitAccountWorkspace(claimA.workspace);
  expect(await readActiveWorkspace()).toEqual(claimA.workspace);

  const unchangedA = await planAccountWorkspace({ scope: scopeA, label: "alice" });
  expect(unchangedA.changed).toBe(false);
  expect(unchangedA.switched).toBe(false);

  const planB = await planAccountWorkspace({ scope: scopeB, label: "bob" });
  expect(planB).toEqual({
    workspace: {
      databaseName: namesB.databaseName,
      fileSystemName: namesB.fileSystemName,
      account: { scope: scopeB, label: "bob" },
    },
    previousAccount: { scope: scopeA, label: "alice" },
    switched: true,
    changed: true,
  });
  // Failed/aborted activation before commit keeps Account A active.
  expect(await readActiveWorkspace()).toEqual(claimA.workspace);

  await commitAccountWorkspace(planB.workspace);
  expect(await readActiveWorkspace()).toEqual(planB.workspace);

  const renameB = await planAccountWorkspace({ scope: scopeB, label: "robert" });
  expect(renameB).toEqual({
    workspace: {
      databaseName: namesB.databaseName,
      fileSystemName: namesB.fileSystemName,
      account: { scope: scopeB, label: "robert" },
    },
    switched: false,
    changed: true,
  });
  await commitAccountWorkspace(renameB.workspace);

  const returnToA = await planAccountWorkspace({ scope: scopeA, label: "alice-new" });
  expect(returnToA).toEqual({
    workspace: {
      databaseName: "logger.records",
      fileSystemName: "logger.images",
      account: { scope: scopeA, label: "alice-new" },
    },
    previousAccount: { scope: scopeB, label: "robert" },
    switched: true,
    changed: true,
  });
  await commitAccountWorkspace(returnToA.workspace);
  expect(await readActiveWorkspace()).toEqual(returnToA.workspace);
});

it("lets only one account claim the default workspace", async () => {
  const accounts = [identityA, identityB].map((identity) => ({
    scope: accountScopeOf(identity, storageBaseUrl),
    label: identity.subject,
  }));
  // Both tabs plan before either commits.
  const plans = await Promise.all(accounts.map(planAccountWorkspace));
  const results = await Promise.allSettled(
    plans.map(({ workspace }) => commitAccountWorkspace(workspace))
  );
  const failed = results.filter((result) => result.status === "rejected");
  expect(failed).toHaveLength(1);
  expect(String(failed[0]?.reason)).toContain("signed in with a different account");
  const winner = plans[results.findIndex((result) => result.status === "fulfilled")];
  expect(await readActiveWorkspace()).toEqual(winner?.workspace);
});

it("prefers userName, userEmail, then subject, strips control/bidi chars, and caps at 120 chars", () => {
  const base = { identity: identityA };
  expect(accountLabelOf({ ...base, userName: "Alice", userEmail: "alice@example.com" })).toBe(
    "Alice"
  );
  expect(
    accountLabelOf({
      ...base,
      userName: "\u0000\u202e\u2066 \u0007 \u2069",
      userEmail: "a\u200elice@example.com\u001f",
    })
  ).toBe("alice@example.com");
  expect(accountLabelOf(base)).toBe("user-a");
  expect(accountLabelOf({ identity: { subject: "\u202e\u0007" } })).toBe("Account");
  expect(accountLabelOf({ userName: "x".repeat(150) })).toHaveLength(120);
});

it.each([
  { databaseName: "../escape", fileSystemName: "logger.images" },
  { databaseName: "logger.records", fileSystemName: "logger/attachments" },
  { databaseName: "-bad", fileSystemName: "logger.images" },
  { databaseName: "logger.records", fileSystemName: "bad." },
  {
    databaseName: "logger.records",
    fileSystemName: "logger.images",
    account: { scope: "not-json", label: "alice" },
  },
  {
    databaseName: "logger.records",
    fileSystemName: "logger.images",
    account: { scope: "[]", label: "alice" },
  },
  {
    databaseName: "logger.records",
    fileSystemName: "logger.images",
    account: { scope: '[""]', label: "alice" },
  },
  {
    databaseName: "logger.records",
    fileSystemName: "logger.images",
    account: { scope: "[123]", label: "alice" },
  },
])("rejects invalid persisted workspace records: %j", async (record) => {
  const saved: AppJson = JSON.parse(JSON.stringify(record));
  await app.local.update((settings) => settings.set("workspace:active", saved));
  await expect(readActiveWorkspace()).rejects.toThrow("Could not read Logger workspace");
});
