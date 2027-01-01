import type {
  PutResourceGrantRequest,
  ResourceGrantResponse,
  ResourceGrantState,
  ResourceKind,
  ResourceMemberRole,
  ScopedStorage,
} from "@ofsdk/sdk";

const SQL_GRANTS: ResourceKind = "sql";
const EMPTY_KEY = "";

export const roleLabels: Record<ResourceMemberRole, string> = {
  "read-only": "Read only",
  "read-write": "Read and write",
};

/** One member of a vault, as the owner's application shows it. */
export type MemberView = {
  subject: string;
  role: ResourceMemberRole;
  state: GrantStateView;
};

/**
 * One state of a member of the owner's vault. The server deletes a revoked grant, so "revoked"
 * is the state this application keeps for a member the owner revoked.
 */
export type GrantStateView = ResourceGrantState | "revoked";

/** One grant row, with the member public key that needs the vault key wrapped to it. */
export type MemberGrant = {
  subject: string;
  role: ResourceMemberRole;
  state: ResourceGrantState;
  publicKey: string;
};

export function toMemberView(grant: MemberGrant): MemberView {
  return { subject: grant.subject, role: grant.role, state: grant.state };
}

/** The Storage Resource that carries this vault's grants, by the local database that owns it. */
export async function memberResourceId(
  storage: ScopedStorage,
  databaseName: string
): Promise<string> {
  const resource = await storage.findSqlDatabaseByCreationKey(databaseName);
  if (!resource) {
    throw new Error("This vault is not on your server yet. Wait until it syncs, then try again.");
  }
  return resource.id;
}

export async function listMemberGrants(
  storage: ScopedStorage,
  resourceId: string
): Promise<MemberGrant[]> {
  const grants: ResourceGrantResponse[] = await storage.listOwnedResourceGrants(
    SQL_GRANTS,
    resourceId
  );
  return grants.map((grant) => ({
    subject: grant.memberSubject,
    role: grant.role,
    state: grant.state,
    publicKey: grant.publicKey,
  }));
}

export async function createMemberGrant(
  storage: ScopedStorage,
  resourceId: string,
  request: PutResourceGrantRequest
): Promise<void> {
  await storage.putResourceGrant(SQL_GRANTS, resourceId, request);
}

export async function revokeMemberGrant(
  storage: ScopedStorage,
  resourceId: string,
  memberSubject: string
): Promise<void> {
  await storage.revokeResourceGrant(SQL_GRANTS, resourceId, memberSubject);
}

/** Grants that carry a submitted public key and still need the vault key wrapped to it. */
export function membersToWrap(grants: readonly MemberGrant[]): MemberGrant[] {
  return grants.filter((grant) => grant.publicKey !== EMPTY_KEY && grant.state === "keyed");
}

/**
 * Wraps the vault key for every member that needs it and stores the protected key on the grant.
 * One member's failure does not strand the others.
 */
export async function wrapMemberKeys(
  storage: ScopedStorage,
  resourceId: string,
  vaultId: string,
  grants: readonly MemberGrant[],
  wrapVaultKey: (publicKey: string) => Promise<string>
): Promise<{ wrapped: string[]; failure: unknown }> {
  const wrapped: string[] = [];
  let failure: unknown;
  for (const grant of membersToWrap(grants)) {
    try {
      const ciphertext = await wrapVaultKey(grant.publicKey);
      // Publish as the owner before making the invite ready, so read-only members can restore it.
      await storage.executeSql(
        resourceId,
        {
          statements: [
            {
              sql: "INSERT INTO protected_vault_keys (vault_id, ciphertext) VALUES (?, ?)",
              params: [vaultId, ciphertext].map((value) => ({
                type: "text",
                value,
              })),
            },
          ],
        },
        ["write"]
      );
      await storage.wrapResourceGrant(SQL_GRANTS, resourceId, grant.subject, ciphertext);
      wrapped.push(grant.subject);
    } catch (cause) {
      failure ??= cause;
    }
  }
  return { wrapped, failure };
}

/**
 * The members the server still reports, plus the revoked members the server no longer lists.
 * A member whose revoke is in progress stays listed until the revoke ends.
 */
export function mergeMembers(
  previous: readonly MemberView[],
  next: readonly MemberView[],
  revokingSubject?: string
) {
  const retained = previous.filter(
    (member) =>
      (member.state === "revoked" || member.subject === revokingSubject) &&
      !next.some((entry) => entry.subject === member.subject)
  );
  return [...next, ...retained].sort((left, right) => left.subject.localeCompare(right.subject));
}
