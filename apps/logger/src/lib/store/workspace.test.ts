// @vitest-environment playwright

import type { Identity, Session } from "@ofsdk/sdk";
import { afterEach, beforeEach, expect, it } from "vitest";
import {
  accountLabelOf,
  accountScopeOf,
  activateAccountWorkspace,
  clearLoggerWorkspaces,
  defaultLoggerWorkspace,
  readActiveWorkspace,
  workspaceNamesForScope,
} from "./workspace";

const identityA: Identity = {
  issuer: "https://node.example/idp",
  subject: "user-a",
  application: "https://logger.example",
  clientId: "client-a",
};

const identityB: Identity = {
  issuer: "https://node.example/idp",
  subject: "user-b",
  application: "https://logger.example",
  clientId: "client-a",
};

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

it("claims default workspace for first account, isolates second, restores first, and updates labels in place", async () => {
  const scopeA = accountScopeOf(identityA);
  const scopeB = accountScopeOf(identityB);
  const namesB = await workspaceNamesForScope(scopeB);
  expect(namesB.databaseName).toMatch(/^logger-[0-9a-f]{64}$/);
  expect(namesB.fileSystemName).toMatch(/^logger-attachments-[0-9a-f]{64}$/);

  const claimA = await activateAccountWorkspace({ scope: scopeA, label: "alice" });
  expect(claimA).toEqual({
    workspace: {
      databaseName: "logger",
      fileSystemName: "logger-attachments",
      account: { scope: scopeA, label: "alice" },
    },
    switched: false,
  });

  const switchToB = await activateAccountWorkspace({ scope: scopeB, label: "bob" });
  expect(switchToB).toEqual({
    workspace: {
      databaseName: namesB.databaseName,
      fileSystemName: namesB.fileSystemName,
      account: { scope: scopeB, label: "bob" },
    },
    previousAccount: { scope: scopeA, label: "alice" },
    switched: true,
  });
  expect(await readActiveWorkspace()).toEqual(switchToB.workspace);

  const renameB = await activateAccountWorkspace({ scope: scopeB, label: "robert" });
  expect(renameB).toEqual({
    workspace: {
      databaseName: namesB.databaseName,
      fileSystemName: namesB.fileSystemName,
      account: { scope: scopeB, label: "robert" },
    },
    switched: false,
  });

  const returnToA = await activateAccountWorkspace({ scope: scopeA, label: "alice-new" });
  expect(returnToA).toEqual({
    workspace: {
      databaseName: "logger",
      fileSystemName: "logger-attachments",
      account: { scope: scopeA, label: "alice-new" },
    },
    previousAccount: { scope: scopeB, label: "robert" },
    switched: true,
  });
  expect(await readActiveWorkspace()).toEqual(returnToA.workspace);
});

it("prefers userName, then userEmail, then identity subject for account labels", () => {
  const base: Session = {
    status: "authenticated",
    generation: 1,
    identity: identityA,
  };
  expect(accountLabelOf({ ...base, userName: "Alice", userEmail: "alice@example.com" })).toBe(
    "Alice"
  );
  expect(accountLabelOf({ ...base, userName: "  ", userEmail: "alice@example.com" })).toBe(
    "alice@example.com"
  );
  expect(accountLabelOf(base)).toBe("user-a");
});
