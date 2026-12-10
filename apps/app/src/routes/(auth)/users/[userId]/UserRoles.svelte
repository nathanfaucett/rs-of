<script lang="ts">
    import type {
        RoleResponse,
        UserApplicationRoleResponse,
    } from "@ofsdk/management-client";
    import { Alert, Card, Field } from "@ofsdk/ui";
    import { onMount } from "svelte";
    import Modal from "$lib/common/components/Modal.svelte";
    import {
        type Application,
        idpAdministration,
    } from "$lib/common/state/idpAdministration";
    import { managementApi } from "$lib/common/state/managementClient.svelte";
    import {
        managementPolicyError,
        managementPolicyStatus,
    } from "$lib/common/state/managementPolicyError";
    import { notifications } from "$lib/common/state/notifications.svelte";

    let { userId }: { userId: string } = $props();
    const installationPolicyId = "00000000-0000-0000-0000-000000000000";
    let userRolesLoading = $state(true);
    let userRolesError = $state<{ text: string; retry: boolean } | null>(null);
    let userRoles = $state.raw<UserApplicationRoleResponse[]>([]);
    let applicationsLoading = $state(true);
    let applicationsError = $state<{ text: string; retry: boolean } | null>(
        null,
    );
    let applications = $state.raw<Application[]>([]);
    let selectedApplicationId = $state("");
    let rolesLoading = $state(false);
    let rolesError = $state<{ text: string; retry: boolean } | null>(null);
    let roles = $state.raw<RoleResponse[]>([]);
    let selectedRoleId = $state("");
    let assigning = $state(false);
    let assignRoleModalRef: Modal;
    let assignError = $state<string | null>(null);
    let revokingRoleId = $state<string | null>(null);
    let writeError = $state<string | null>(null);
    let availableRoles = $derived(
        roles.filter(
            (role) =>
                !userRoles.some(
                    (userRole) =>
                        userRole.applicationId === selectedApplicationId &&
                        userRole.roleId === role.id,
                ),
        ),
    );

    function applicationName(applicationId: string): string {
        if (applicationId === installationPolicyId) return "Installation-wide";
        return (
            applications.find((application) => application.id === applicationId)
                ?.name ?? applicationId
        );
    }

    function syncRoleSelection() {
        if (!availableRoles.some((role) => role.id === selectedRoleId)) {
            selectedRoleId = availableRoles[0]?.id ?? "";
        }
    }

    async function load() {
        userRolesLoading = true;
        userRolesError = null;
        try {
            userRoles = await managementApi.listUserRolesAcrossApplications({
                userId,
            });
            syncRoleSelection();
        } catch (cause) {
            userRolesError = {
                text: managementPolicyError(cause, "view assigned roles"),
                retry: managementPolicyStatus(cause) !== 403,
            };
        } finally {
            userRolesLoading = false;
        }
    }

    async function loadRoles() {
        const applicationId = selectedApplicationId;
        rolesLoading = true;
        rolesError = null;
        roles = [];
        selectedRoleId = "";
        if (!applicationId) {
            rolesLoading = false;
            return;
        }
        try {
            const result = await managementApi.listRoles({
                applicationId,
                offset: 0,
                limit: 100,
            });
            if (applicationId !== selectedApplicationId) return;
            roles = result;
            syncRoleSelection();
        } catch (cause) {
            if (applicationId !== selectedApplicationId) return;
            rolesError = {
                text: managementPolicyError(cause, "list roles"),
                retry: managementPolicyStatus(cause) !== 403,
            };
        } finally {
            if (applicationId === selectedApplicationId) rolesLoading = false;
        }
    }

    async function loadApplications() {
        applicationsLoading = true;
        applicationsError = null;
        try {
            applications = await idpAdministration.listApplications({
                offset: 0,
                limit: 100,
            });
            if (
                !applications.some(
                    (application) => application.id === selectedApplicationId,
                )
            ) {
                selectedApplicationId = applications[0]?.id ?? "";
            }
            await loadRoles();
        } catch (cause) {
            applicationsError = {
                text: managementPolicyError(cause, "list applications"),
                retry: managementPolicyStatus(cause) !== 403,
            };
        } finally {
            applicationsLoading = false;
        }
    }

    function openAssignRole() {
        assignError = null;
        assignRoleModalRef.show();
    }

    async function onAssignRole(event: SubmitEvent) {
        event.preventDefault();
        const applicationId = selectedApplicationId;
        const roleId = selectedRoleId;
        if (!applicationId || !roleId) {
            notifications.add("Select an application and role", "error");
            return;
        }
        assignError = null;
        assigning = true;
        try {
            await managementApi.assignRoleToUser({
                applicationId,
                userId,
                roleId,
            });
            notifications.add("Role assigned", "success");
            await load();
            assignRoleModalRef.close();
        } catch (cause) {
            assignError = managementPolicyError(cause, "assign a role");
        } finally {
            assigning = false;
        }
    }

    async function onRevokeRole(userRole: UserApplicationRoleResponse) {
        if (!confirm(`Revoke role "${userRole.roleName}"?`)) return;
        writeError = null;
        revokingRoleId = userRole.roleId;
        try {
            await managementApi.revokeRoleFromUser({
                applicationId: userRole.applicationId,
                userId,
                roleId: userRole.roleId,
            });
            notifications.add("Role revoked", "success");
            await load();
        } catch (cause) {
            writeError = managementPolicyError(cause, "revoke a role");
        } finally {
            revokingRoleId = null;
        }
    }

    onMount(() => {
        // Do not issue concurrent IdP token exchanges for the initial reads.
        void load().then(loadApplications);
    });
</script>

{#snippet roleActions()}
    {#if !applicationsError}
        <button
            class="btn btn-primary btn-sm"
            type="button"
            onclick={openAssignRole}
            disabled={applicationsLoading ||
                assigning ||
                revokingRoleId !== null}
        >
            Assign role
        </button>
    {/if}
{/snippet}
<Card
    title="Assigned roles"
    description="View Installation-wide and Application roles. Assign or revoke Application roles."
    actions={roleActions}
>
    {#if applicationsError}
        <Alert tone="danger">{applicationsError.text}</Alert>
        {#if applicationsError.retry}
            <button
                class="btn btn-secondary btn-md"
                type="button"
                onclick={loadApplications}
            >
                Retry
            </button>
        {/if}
    {/if}
    {#if writeError}<Alert tone="danger">{writeError}</Alert>{/if}

    {#if userRolesError}
        <Alert tone="danger">{userRolesError.text}</Alert>
        {#if userRolesError.retry}
            <button
                class="btn btn-secondary btn-md"
                type="button"
                onclick={load}
            >
                Retry
            </button>
        {/if}
    {:else if userRolesLoading}
        <Card tone="subtle">Loading roles...</Card>
    {:else if userRoles.length === 0}
        <Card tone="subtle">No roles assigned.</Card>
    {:else}
        <div class="overflow-x-auto rounded-card border border-line bg-surface">
            <table class="table">
                <thead>
                    <tr>
                        <th>Scope</th>
                        <th>Role ID</th>
                        <th>Name</th>
                        <th>Description</th>
                        <th>Actions</th>
                    </tr>
                </thead>
                <tbody>
                    {#each userRoles as userRole (`${userRole.applicationId}-${userRole.roleId}`)}
                        <tr>
                            <td data-label="Scope">
                                {applicationName(userRole.applicationId)}
                            </td>
                            <td data-label="Role ID">{userRole.roleId}</td>
                            <td data-label="Name">{userRole.roleName}</td>
                            <td data-label="Description">
                                {userRole.roleDescription ?? "-"}
                            </td>
                            <td data-label="Actions">
                                {#if userRole.applicationId !== installationPolicyId}
                                    <button
                                        class="btn btn-danger btn-md"
                                        type="button"
                                        onclick={() => onRevokeRole(userRole)}
                                        disabled={assigning ||
                                            revokingRoleId !== null}
                                    >
                                        {revokingRoleId === userRole.roleId
                                            ? "Revoking..."
                                            : "Revoke"}
                                    </button>
                                {:else}
                                    -
                                {/if}
                            </td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        </div>
    {/if}
</Card>

<Modal bind:this={assignRoleModalRef} title="Assign Role">
    <form class="flex flex-col gap-4" onsubmit={onAssignRole}>
        <Field label="Application" required>
            {#snippet children(control)}
                <select
                    {...control}
                    value={selectedApplicationId}
                    disabled={applicationsLoading || assigning}
                    onchange={(event) => {
                        selectedApplicationId = event.currentTarget.value;
                        void loadRoles();
                    }}
                >
                    <option value="">Select application</option>
                    {#each applications as application (application.id)}
                        <option value={application.id}>
                            {application.name}
                        </option>
                    {/each}
                </select>
            {/snippet}
        </Field>
        <Field label="Role" required>
            {#snippet children(control)}
                <select
                    {...control}
                    bind:value={selectedRoleId}
                    disabled={rolesLoading || assigning}
                >
                    <option value="">Select role</option>
                    {#each availableRoles as role (role.id)}
                        <option value={role.id}>{role.name}</option>
                    {/each}
                </select>
            {/snippet}
        </Field>
        {#if rolesError}
            <Alert tone="danger">{rolesError.text}</Alert>
            {#if rolesError.retry}
                <button
                    class="btn btn-secondary btn-md"
                    type="button"
                    onclick={loadRoles}
                >
                    Retry
                </button>
            {/if}
        {/if}
        {#if assignError}<Alert tone="danger">{assignError}</Alert>{/if}
        <div class="flex justify-end gap-2">
            <button
                class="btn btn-secondary btn-md"
                type="button"
                onclick={() => assignRoleModalRef.close()}
                disabled={assigning}
            >
                Cancel
            </button>
            <button
                class="btn btn-primary btn-md"
                type="submit"
                disabled={!selectedApplicationId ||
                    !selectedRoleId ||
                    rolesLoading ||
                    assigning}
            >
                {assigning ? "Assigning..." : "Assign"}
            </button>
        </div>
    </form>
</Modal>
