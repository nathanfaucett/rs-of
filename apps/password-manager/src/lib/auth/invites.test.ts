import { expect, test } from "vitest";
import { type InviteView, inviteNextStep } from "./invites";

const invites = (...states: InviteView["state"][]): InviteView[] =>
  states.map((state, index) => ({
    resourceId: `resource-${index}`,
    ownerSubject: "owner",
    role: "read-write",
    state,
  }));

test("shows the next step of the invite that needs the User first", () => {
  expect(inviteNextStep(invites("keyed", "pending", "ready"), true)).toContain("You have access");
  expect(inviteNextStep(invites("keyed", "pending"), true)).toContain("accept the invite");
  expect(inviteNextStep(invites("claimed", "keyed"), true)).toMatch(/^You accepted .* Wait until/);
});

test("tells a User without an account vault to create one", () => {
  expect(inviteNextStep(invites("pending"), false)).toContain("Create an account vault");
});

test("shows no step when no invite waits", () => {
  expect(inviteNextStep([], false)).toBeUndefined();
  expect(inviteNextStep(invites("claimed"), true)).toBeUndefined();
});
