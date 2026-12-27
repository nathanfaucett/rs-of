import {
    ReplicaReadiness,
    type ResourceKind,
    type SelectionReadiness,
} from "@ofsdk/storage-client/generated";

export interface ReadinessDisplay {
    label: string;
    detail: string;
}

export function selectionReadinessKey(
    resourceKind: ResourceKind,
    resourceId: string,
): string {
    return `${resourceKind}:${resourceId}`;
}

export function indexSelectionReadiness(
    entries: readonly SelectionReadiness[] | undefined,
): Map<string, ReplicaReadiness> {
    const map = new Map<string, ReplicaReadiness>();
    if (!entries) return map;
    for (const entry of entries) {
        map.set(
            selectionReadinessKey(entry.resourceKind, entry.resourceId),
            entry.readiness,
        );
    }
    return map;
}

export function formatReplicaReadiness(
    readiness: ReplicaReadiness | undefined,
): ReadinessDisplay {
    switch (readiness) {
        case ReplicaReadiness.Synchronized:
            return {
                label: "Synchronized",
                detail: "Verified exchange completed at the current local state.",
            };
        case ReplicaReadiness.Local:
            return {
                label: "Local",
                detail: "Locally usable on this Node; exchange not yet verified.",
            };
        case ReplicaReadiness.Incomplete:
            return {
                label: "Incomplete",
                detail: "Metadata arrived without all required file bytes.",
            };
        case ReplicaReadiness.ProviderRequired:
            return {
                label: "Provider required",
                detail: "Passthrough copy requires a reachable provider to read bytes.",
            };
        case ReplicaReadiness.Pending:
            return {
                label: "Pending",
                detail: "Selected, but no local copy exists on this Node yet.",
            };
        case ReplicaReadiness.Unknown:
        default:
            return {
                label: "Unknown",
                detail: "Not reported by this Node (remote Device or unverified).",
            };
    }
}
