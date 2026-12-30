import { ReplicaReadiness, ResourceKind } from "@ofsdk/storage-client/generated";
import { describe, expect, it } from "vitest";
import {
  formatReplicaReadiness,
  indexSelectionReadiness,
  selectionReadinessKey,
} from "./replicaReadiness";

describe("replicaReadiness", () => {
  it("indexes readiness entries by resource kind and id", () => {
    const map = indexSelectionReadiness([
      {
        resourceKind: ResourceKind.Sql,
        resourceId: "sql-1",
        readiness: ReplicaReadiness.Synchronized,
      },
      {
        resourceKind: ResourceKind.Filesystem,
        resourceId: "fs-1",
        readiness: ReplicaReadiness.Incomplete,
      },
    ]);
    expect(map.get(selectionReadinessKey(ResourceKind.Sql, "sql-1"))).toBe(
      ReplicaReadiness.Synchronized
    );
    expect(map.get(selectionReadinessKey(ResourceKind.Filesystem, "fs-1"))).toBe(
      ReplicaReadiness.Incomplete
    );
  });

  it("formats all readiness states clearly", () => {
    expect(formatReplicaReadiness(ReplicaReadiness.Synchronized).label).toBe("Synchronized");
    expect(formatReplicaReadiness(ReplicaReadiness.Local).label).toBe("Local");
    expect(formatReplicaReadiness(ReplicaReadiness.Incomplete).label).toBe("Incomplete");
    expect(formatReplicaReadiness(ReplicaReadiness.ProviderRequired).label).toBe(
      "Provider required"
    );
    expect(formatReplicaReadiness(ReplicaReadiness.Pending).label).toBe("Pending");
    expect(formatReplicaReadiness(ReplicaReadiness.Unknown).label).toBe("Unknown");
    expect(formatReplicaReadiness(undefined).label).toBe("Unknown");
  });
});

it("keeps a saved Selection with no observation Unknown and offers a refresh", () => {
  const readiness = indexSelectionReadiness(undefined);
  expect(
    formatReplicaReadiness(readiness.get(selectionReadinessKey(ResourceKind.Sql, "sql-1")))
  ).toMatchObject({ label: "Unknown", detail: expect.stringContaining("Refresh readiness") });
});
