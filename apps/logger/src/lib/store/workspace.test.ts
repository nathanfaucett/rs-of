// @vitest-environment playwright

import { afterEach, beforeEach, expect, it } from "vitest";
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

function writeRawActiveWorkspace(value: unknown): Promise<void> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open("logger-workspaces", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("local");
    request.onerror = () => reject(request.error);
    request.onsuccess = () => {
      const db = request.result;
      try {
        const tx = db.transaction("local", "readwrite");
        tx.objectStore("local").put(value, "active");
        tx.oncomplete = () => {
          db.close();
          resolve();
        };
        tx.onabort = () => {
          db.close();
          reject(tx.error ?? new Error("Transaction aborted"));
        };
      } catch (cause) {
        db.close();
        reject(cause);
      }
    };
  });
}

beforeEach(async () => {
  await clearLoggerWorkspaces();
});

afterEach(async () => {
  await clearLoggerWorkspaces();
});

it("defaults to the unclaimed logger workspace before any account claims it", async () => {
  expect(defaultLoggerWorkspace()).toEqual({
    databaseName: "logger",
    fileSystemName: "logger-attachments",
  });
  expect(await readActiveWorkspace()).toEqual({
    databaseName: "logger",
    fileSystemName: "logger-attachments",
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

it("plans workspace activation without writing IDB until commit", async () => {
  const scopeA = accountScopeOf(identityA, storageBaseUrl);
  const scopeB = accountScopeOf(identityB, storageBaseUrl);
  const namesB = await workspaceNamesForScope(scopeB);
  expect(namesB.databaseName).toMatch(/^logger-[0-9a-f]{64}$/);
  expect(namesB.fileSystemName).toMatch(/^logger-attachments-[0-9a-f]{64}$/);

  const claimA = await planAccountWorkspace({ scope: scopeA, label: "alice" });
  expect(claimA).toEqual({
    workspace: {
      databaseName: "logger",
      fileSystemName: "logger-attachments",
      account: { scope: scopeA, label: "alice" },
    },
    switched: false,
    changed: true,
  });
  // Uncommitted plan must leave IDB unclaimed.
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
      databaseName: "logger",
      fileSystemName: "logger-attachments",
      account: { scope: scopeA, label: "alice-new" },
    },
    previousAccount: { scope: scopeB, label: "robert" },
    switched: true,
    changed: true,
  });
  await commitAccountWorkspace(returnToA.workspace);
  expect(await readActiveWorkspace()).toEqual(returnToA.workspace);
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
  { databaseName: "../escape", fileSystemName: "logger-attachments" },
  { databaseName: "logger", fileSystemName: "logger/attachments" },
  { databaseName: "-bad", fileSystemName: "logger-attachments" },
  { databaseName: "logger", fileSystemName: "bad." },
  {
    databaseName: "logger",
    fileSystemName: "logger-attachments",
    account: { scope: "not-json", label: "alice" },
  },
  {
    databaseName: "logger",
    fileSystemName: "logger-attachments",
    account: { scope: "[]", label: "alice" },
  },
  {
    databaseName: "logger",
    fileSystemName: "logger-attachments",
    account: { scope: '[""]', label: "alice" },
  },
  {
    databaseName: "logger",
    fileSystemName: "logger-attachments",
    account: { scope: "[123]", label: "alice" },
  },
])("rejects invalid persisted workspace records: %j", async (record) => {
  await writeRawActiveWorkspace(record);
  await expect(readActiveWorkspace()).rejects.toThrow("Could not read Logger workspace");
});
