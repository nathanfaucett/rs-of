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
  /** The User who shared the Resource. */
  ownerSubject: string;
  role: ResourceMemberRole;
  state: ResourceGrantState;
  wrappedKey: string;
};

/** One grant as this User sees it: the owner, role, and state, never any key material. */
export type InviteView = Omit<InviteGrant, "wrappedKey">;

export function toInviteView(grant: InviteGrant): InviteView {
  const { resourceId, ownerSubject, role, state } = grant;
  return { resourceId, ownerSubject, role, state };
}

/** What the User must do next for the shared vaults that wait, or undefined when none waits. */
export function inviteNextStep(
  invites: readonly InviteView[],
  hasAccountVault: boolean
): string | undefined {
  const waits = (state: InviteView["state"]) => invites.some((invite) => invite.state === state);
  if (!waits("ready") && !waits("pending") && !waits("keyed")) return undefined;
  if (!hasAccountVault)
    return "Another person shared a vault with you. Create an account vault in the vault list, then open Settings → Sharing to accept the invite.";
  if (waits("ready"))
    return "You have access to a shared vault. Open an account vault, then open Settings → Sharing to open the shared vault.";
  if (waits("pending"))
    return "Another person shared a vault with you. Open an account vault, then open Settings → Sharing to accept the invite.";
  return "You accepted a shared vault. Wait until the owner opens it while signed in, then look in Settings → Sharing.";
}

/** Every grant the server addresses to this User, across every shared Resource. */
export async function listInvites(storage: ScopedStorage, subject: string): Promise<InviteGrant[]> {
  const grants: ResourceGrantResponse[] = await storage.listResourceGrants(SQL_GRANTS);
  return grants
    .filter((grant) => grant.memberSubject === subject)
    .map((grant) => ({
      resourceId: grant.resourceId,
      ownerSubject: grant.ownerSubject,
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
