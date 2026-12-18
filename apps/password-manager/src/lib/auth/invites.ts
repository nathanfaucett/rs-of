import type {
  ResourceGrantResponse,
  ResourceGrantState,
  ResourceKind,
  ResourceMemberRole,
  ScopedStorage,
} from "@ofsdk/sdk";

const SQL_GRANTS: ResourceKind = "sql";

/** One grant that addresses this User, and the shared Resource it opens. */
export type InviteGrant = {
  resourceId: string;
  role: ResourceMemberRole;
  state: ResourceGrantState;
  wrappedKey: string;
};

/** One grant as this User sees it: the role and the state, never any key material. */
export type InviteView = Omit<InviteGrant, "wrappedKey">;

export function toInviteView(grant: InviteGrant): InviteView {
  const { resourceId, role, state } = grant;
  return { resourceId, role, state };
}

/** Every grant the server addresses to this User, across every shared Resource. */
export async function listInvites(storage: ScopedStorage, subject: string): Promise<InviteGrant[]> {
  const grants: ResourceGrantResponse[] = await storage.listResourceGrants(SQL_GRANTS);
  return grants
    .filter((grant) => grant.memberSubject === subject)
    .map((grant) => ({
      resourceId: grant.resourceId,
      role: grant.role,
      state: grant.state,
      wrappedKey: grant.wrappedKey,
    }));
}

/** Submits this User's public key, so the owner can wrap the vault key to it. */
export async function submitMemberPublicKey(
  storage: ScopedStorage,
  resourceId: string,
  publicKey: string
): Promise<void> {
  await storage.submitResourceGrantPublicKey(SQL_GRANTS, resourceId, publicKey);
}

/** Claims a ready grant, which completes the join for this User. */
export async function claimMemberGrant(storage: ScopedStorage, resourceId: string): Promise<void> {
  await storage.claimResourceGrant(SQL_GRANTS, resourceId);
}

/** Grants that still need this User's public key before the owner can wrap the vault key. */
export function invitesNeedingKey(grants: readonly InviteGrant[]): InviteGrant[] {
  return grants.filter((grant) => grant.state === "pending");
}

/** Grants that carry the wrapped vault key, so this User can open the vault they address. */
export function keyedInvites(grants: readonly InviteGrant[]): InviteGrant[] {
  return grants.filter((grant) => grant.wrappedKey !== "");
}

/** The listed grants, with every one this User just claimed in the claimed state. */
export function claimedInvites(
  grants: readonly InviteGrant[],
  resourceIds: ReadonlySet<string>
): InviteGrant[] {
  return grants.map((grant) =>
    resourceIds.has(grant.resourceId) ? { ...grant, state: "claimed" as const } : grant
  );
}
