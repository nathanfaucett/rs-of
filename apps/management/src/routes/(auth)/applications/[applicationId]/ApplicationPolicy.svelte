<script lang="ts">
    import type {
        PermissionResponse,
        RoleResponse,
    } from "@ofsdk/management-client";
    import {
        Alert,
        Button,
        Card,
        Checkbox,
        CheckboxGroup,
        Dialog,
        FormField,
        fieldLabelVariants,
        Input,
        Textarea,
    } from "@ofsdk/ui";

    import { onMount } from "svelte";
    import { managementApi } from "$lib/common/state/managementClient.svelte";
    import {
        managementPolicyError,
        managementPolicyStatus,
    } from "$lib/common/state/managementPolicyError";
    import { notifications } from "$lib/common/state/notifications.svelte";

    let { applicationId }: { applicationId: string } = $props();

    let rolesLoading = $state(true);
    let rolesError = $state<{ text: string; retry: boolean } | null>(null);
    let roleWriteError = $state<string | null>(null);
    let roleCreateError = $state<string | null>(null);
    let createRoleModalRef: Dialog;
    let creatingRole = $state(false);
    let deletingRoleId = $state<string | null>(null);
    let roles = $state.raw<RoleResponse[]>([]);
    let roleName = $state("");
    let roleDescription = $state("");

    let permissionsLoading = $state(true);
    let permissionsError = $state<{ text: string; retry: boolean } | null>(
        null,
    );
    let permissionWriteError = $state<string | null>(null);
    let permissionCreateError = $state<string | null>(null);
    let createPermissionModalRef: Dialog;
    let creatingPermission = $state(false);
    let deletingPermissionId = $state<string | null>(null);
    let permissions = $state.raw<PermissionResponse[]>([]);
    let permissionName = $state("");
    let permissionDescription = $state("");

    let editRoleModalRef: Dialog;
    let editingRole = $state.raw<RoleResponse | null>(null);
    let editRoleName = $state("");
    let editRoleDescription = $state("");
    let rolePermissionsLoading = $state(false);
    let rolePermissionsError = $state<{ text: string; retry: boolean } | null>(
        null,
    );
    let assignedPermissionIds = $state.raw<Set<string>>(new Set());
    let editedPermissionIds = $state<string[]>([]);
    let roleEditError = $state<string | null>(null);
    let savingRole = $state(false);
    let rolePermissionsRequest = 0;
    const roleMetadataChanged = $derived.by(() => {
        if (!editingRole) return false;
        return (
            editRoleName.trim() !== editingRole.name ||
            (editRoleDescription.trim() || undefined) !==
                (editingRole.description ?? undefined)
        );
    });

    function openCreateRole() {
        roleCreateError = null;
        createRoleModalRef.show();
    }

    function openCreatePermission() {
        permissionCreateError = null;
        createPermissionModalRef.show();
    }

    function openEditRole(role: RoleResponse) {
        editingRole = role;
        editRoleName = role.name;
        editRoleDescription = role.description ?? "";
        assignedPermissionIds = new Set();
        editedPermissionIds = [];
        rolePermissionsError = null;
        roleEditError = null;
        editRoleModalRef.show();
        void loadRolePermissions(role.id);
    }

    function formatTimestamp(value: number): string {
        return new Date(value * 1000).toLocaleString();
    }

    async function loadRoles() {
        rolesLoading = true;
        rolesError = null;

        try {
            roles = await managementApi.listRoles({
                applicationId,
                offset: 0,
                limit: 100,
            });
        } catch (cause) {
            rolesError = {
                text: managementPolicyError(cause, "list roles"),
                retry: managementPolicyStatus(cause) !== 403,
            };
        } finally {
            rolesLoading = false;
        }
    }

    async function loadPermissions() {
        permissionsLoading = true;
        permissionsError = null;

        try {
            permissions = await managementApi.listPermissions({
                applicationId,
                offset: 0,
                limit: 100,
            });
        } catch (cause) {
            permissionsError = {
                text: managementPolicyError(cause, "list permissions"),
                retry: managementPolicyStatus(cause) !== 403,
            };
        } finally {
            permissionsLoading = false;
        }
    }

    async function loadRolePermissions(roleId = editingRole?.id) {
        if (!roleId) return;
        const request = ++rolePermissionsRequest;

        rolePermissionsLoading = true;
        rolePermissionsError = null;
        try {
            const result = await managementApi.listRolePermissions({
                applicationId,
                roleId,
            });
            if (
                request !== rolePermissionsRequest ||
                editingRole?.id !== roleId
            )
                return;
            assignedPermissionIds = new Set(
                result.map((permission) => permission.id),
            );
            editedPermissionIds = result.map((permission) => permission.id);
        } catch (cause) {
            if (
                request !== rolePermissionsRequest ||
                editingRole?.id !== roleId
            )
                return;
            rolePermissionsError = {
                text: managementPolicyError(
                    cause,
                    "list permissions for this role",
                ),
                retry: managementPolicyStatus(cause) !== 403,
            };
        } finally {
            if (
                request === rolePermissionsRequest &&
                editingRole?.id === roleId
            )
                rolePermissionsLoading = false;
        }
    }

    async function onCreateRole(event: SubmitEvent) {
        event.preventDefault();

        if (creatingRole) return;
        if (!roleName.trim()) {
            notifications.add("Role name is required", "error");
            return;
        }

        roleCreateError = null;
        creatingRole = true;
        try {
            await managementApi.createRole({
                applicationId,
                createRoleRequest: {
                    name: roleName.trim(),
                    description: roleDescription.trim() || undefined,
                },
            });
            roleName = "";
            roleDescription = "";
            notifications.add("Role created", "success");
            await loadRoles();
            createRoleModalRef.close();
        } catch (cause) {
            roleCreateError = managementPolicyError(cause, "create a role");
        } finally {
            creatingRole = false;
        }
    }

    async function onSaveRole(event: SubmitEvent) {
        event.preventDefault();
        const role = editingRole;
        const metadataChanged = roleMetadataChanged;
        if (
            !role ||
            savingRole ||
            (!metadataChanged &&
                (rolePermissionsLoading || rolePermissionsError))
        )
            return;
        if (!editRoleName.trim()) {
            roleEditError = "Role name is required.";
            return;
        }

        roleEditError = null;
        savingRole = true;
        let saveAction = "update the role";
        try {
            if (metadataChanged) {
                const updated = await managementApi.updateRole({
                    applicationId,
                    roleId: role.id,
                    createRoleRequest: {
                        name: editRoleName.trim(),
                        description: editRoleDescription.trim() || undefined,
                    },
                });
                roles = roles.map((current) =>
                    current.id === updated.id ? updated : current,
                );
                if (editingRole?.id === role.id) editingRole = updated;
            }

            if (!rolePermissionsLoading && !rolePermissionsError) {
                const selected = new Set(editedPermissionIds);
                for (const permissionId of selected) {
                    if (assignedPermissionIds.has(permissionId)) continue;
                    saveAction = "assign a permission";
                    await managementApi.assignPermissionToRole({
                        applicationId,
                        roleId: role.id,
                        permissionId,
                    });
                    assignedPermissionIds = new Set([
                        ...assignedPermissionIds,
                        permissionId,
                    ]);
                }
                for (const permissionId of [...assignedPermissionIds]) {
                    if (selected.has(permissionId)) continue;
                    saveAction = "revoke a permission";
                    await managementApi.revokePermissionFromRole({
                        applicationId,
                        roleId: role.id,
                        permissionId,
                    });
                    const remaining = new Set(assignedPermissionIds);
                    remaining.delete(permissionId);
                    assignedPermissionIds = remaining;
                }
            }

            notifications.add("Role saved", "success");
            await loadRoles();
            editRoleModalRef.close();
        } catch (cause) {
            roleEditError = `${managementPolicyError(cause, saveAction)} Changes completed before the error remain saved.`;
        } finally {
            savingRole = false;
        }
    }

    async function onDeleteRole(role: RoleResponse) {
        if (!confirm(`Delete role "${role.name}"?`)) {
            return;
        }

        roleWriteError = null;
        deletingRoleId = role.id;
        try {
            await managementApi.deleteRole({
                applicationId,
                roleId: role.id,
            });
            notifications.add("Role deleted", "success");
            await loadRoles();
        } catch (cause) {
            roleWriteError = managementPolicyError(cause, "delete a role");
        } finally {
            deletingRoleId = null;
        }
    }

    async function onCreatePermission(event: SubmitEvent) {
        event.preventDefault();

        if (creatingPermission) return;
        if (!permissionName.trim()) {
            notifications.add("Permission name is required", "error");
            return;
        }

        permissionCreateError = null;
        creatingPermission = true;
        try {
            await managementApi.createPermission({
                applicationId,
                createPermissionRequest: {
                    name: permissionName.trim(),
                    description: permissionDescription.trim() || undefined,
                },
            });
            permissionName = "";
            permissionDescription = "";
            notifications.add("Permission created", "success");
            await loadPermissions();
            createPermissionModalRef.close();
        } catch (cause) {
            permissionCreateError = managementPolicyError(
                cause,
                "create a permission",
            );
        } finally {
            creatingPermission = false;
        }
    }

    async function onDeletePermission(permission: PermissionResponse) {
        if (!confirm(`Delete permission "${permission.name}"?`)) {
            return;
        }

        permissionWriteError = null;
        deletingPermissionId = permission.id;
        try {
            await managementApi.deletePermission({
                applicationId,
                permissionId: permission.id,
            });
            notifications.add("Permission deleted", "success");
            await loadPermissions();
        } catch (cause) {
            permissionWriteError = managementPolicyError(
                cause,
                "delete a permission",
            );
        } finally {
            deletingPermissionId = null;
        }
    }

    onMount(() => {
        // Do not issue concurrent IdP token exchanges for the initial policy reads.
        void loadRoles().then(loadPermissions);
    });
</script>

{#snippet roleActions()}
    {#if !rolesLoading && !rolesError}
        <Button
            variant="default"
            size="sm"
            type="button"
            onclick={openCreateRole}
        >
            Add role
        </Button>
    {/if}
{/snippet}
<Card title="Roles" actions={roleActions}>
    {#if roleWriteError}<Alert tone="danger">{roleWriteError}</Alert>{/if}

    {#if rolesError}
        <Alert tone="danger">{rolesError.text}</Alert>
        {#if rolesError.retry}
            <Button
                variant="secondary"
                size="md"
                type="button"
                onclick={loadRoles}
            >
                Retry
            </Button>
        {/if}
    {:else if rolesLoading}
        <Card tone="subtle">Loading roles...</Card>
    {:else if roles.length === 0}
        <Card tone="subtle">No roles found.</Card>
    {:else}
        <div class="overflow-x-auto rounded-xl border border-border bg-card">
            <table class="table">
                <thead>
                    <tr>
                        <th>ID</th>
                        <th>Name</th>
                        <th>Description</th>
                        <th>Updated</th>
                        <th>Actions</th>
                    </tr>
                </thead>
                <tbody>
                    {#each roles as role (role.id)}
                        <tr>
                            <td data-label="ID">{role.id}</td>
                            <td data-label="Name">{role.name}</td>
                            <td data-label="Description">
                                {role.description ?? "-"}
                            </td>
                            <td data-label="Updated">
                                {formatTimestamp(role.updatedAt)}
                            </td>
                            <td data-label="Actions">
                                <div class="flex flex-wrap gap-2">
                                    <Button
                                        variant="secondary"
                                        size="md"
                                        type="button"
                                        onclick={() => openEditRole(role)}
                                        disabled={deletingRoleId !== null ||
                                            savingRole}
                                    >
                                        Edit
                                    </Button>
                                    <Button
                                        variant="destructive"
                                        size="md"
                                        type="button"
                                        onclick={() => onDeleteRole(role)}
                                        disabled={deletingRoleId !== null ||
                                            savingRole}
                                    >
                                        {deletingRoleId === role.id
                                            ? "Deleting..."
                                            : "Delete"}
                                    </Button>
                                </div>
                            </td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        </div>
    {/if}
</Card>

{#snippet permissionActions()}
    {#if !permissionsLoading && !permissionsError}
        <Button
            variant="default"
            size="sm"
            type="button"
            onclick={openCreatePermission}
        >
            Add permission
        </Button>
    {/if}
{/snippet}
<Card title="Permissions" actions={permissionActions}>
    {#if permissionWriteError}
        <Alert tone="danger">{permissionWriteError}</Alert>
    {/if}

    {#if permissionsError}
        <Alert tone="danger">{permissionsError.text}</Alert>
        {#if permissionsError.retry}
            <Button
                variant="secondary"
                size="md"
                type="button"
                onclick={loadPermissions}
            >
                Retry
            </Button>
        {/if}
    {:else if permissionsLoading}
        <Card tone="subtle">Loading permissions...</Card>
    {:else if permissions.length === 0}
        <Card tone="subtle">No permissions found.</Card>
    {:else}
        <div class="overflow-x-auto rounded-xl border border-border bg-card">
            <table class="table">
                <thead>
                    <tr>
                        <th>ID</th>
                        <th>Name</th>
                        <th>Description</th>
                        <th>Updated</th>
                        <th>Actions</th>
                    </tr>
                </thead>
                <tbody>
                    {#each permissions as permission (permission.id)}
                        <tr>
                            <td data-label="ID">{permission.id}</td>
                            <td data-label="Name">{permission.name}</td>
                            <td data-label="Description">
                                {permission.description ?? "-"}
                            </td>
                            <td data-label="Updated">
                                {formatTimestamp(permission.updatedAt)}
                            </td>
                            <td data-label="Actions">
                                <Button
                                    variant="destructive"
                                    size="md"
                                    type="button"
                                    onclick={() =>
                                        onDeletePermission(permission)}
                                    disabled={deletingPermissionId !== null}
                                >
                                    {deletingPermissionId === permission.id
                                        ? "Deleting..."
                                        : "Delete"}
                                </Button>
                            </td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        </div>
    {/if}
</Card>

<Dialog bind:this={createRoleModalRef} title="Create Role">
    <form class="flex flex-col gap-4" onsubmit={onCreateRole}>
        <FormField label="Name" required>
            {#snippet children(control)}
                <Input {...control} bind:value={roleName} type="text" />
            {/snippet}
        </FormField>
        <FormField label="Description">
            {#snippet children(control)}
                <Textarea {...control} bind:value={roleDescription} rows={2}
                ></Textarea>
            {/snippet}
        </FormField>
        {#if roleCreateError}<Alert tone="danger">{roleCreateError}</Alert>{/if}
        <div class="flex justify-end gap-2">
            <Button
                variant="secondary"
                size="md"
                type="button"
                onclick={() => createRoleModalRef.close()}
                disabled={creatingRole}
            >
                Cancel
            </Button>
            <Button
                variant="default"
                size="md"
                type="submit"
                disabled={creatingRole}
            >
                {creatingRole ? "Creating..." : "Create role"}
            </Button>
        </div>
    </form>
</Dialog>

<Dialog bind:this={editRoleModalRef} title="Edit Role">
    {#if editingRole}
        <form class="flex flex-col gap-4" onsubmit={onSaveRole}>
            <p class="mb-0 break-all text-sm text-muted-foreground">
                ID: {editingRole.id}
            </p>
            <FormField label="Name" required>
                {#snippet children(control)}
                    <Input
                        {...control}
                        bind:value={editRoleName}
                        type="text"
                        disabled={savingRole}
                    />
                {/snippet}
            </FormField>
            <FormField label="Description">
                {#snippet children(control)}
                    <Textarea
                        {...control}
                        bind:value={editRoleDescription}
                        rows={2}
                        disabled={savingRole}
                    ></Textarea>
                {/snippet}
            </FormField>
            <div class="flex flex-col gap-2">
                <span class={fieldLabelVariants()}>Permissions</span>
                {#if rolePermissionsError}
                    <Alert tone="danger">{rolePermissionsError.text}</Alert>
                    {#if rolePermissionsError.retry}
                        <Button
                            variant="secondary"
                            size="md"
                            class="self-start"
                            type="button"
                            onclick={() => loadRolePermissions()}
                            disabled={savingRole}
                        >
                            Retry
                        </Button>
                    {/if}
                {:else if rolePermissionsLoading}
                    <Card tone="subtle">Loading role permissions...</Card>
                {:else if permissions.length === 0}
                    <p class="mb-0 text-sm text-muted-foreground">
                        No permissions defined. Add a permission first.
                    </p>
                {:else}
                    <CheckboxGroup
                        bind:value={editedPermissionIds}
                        disabled={savingRole}
                        class="flex flex-col gap-2"
                    >
                        {#each permissions as permission (permission.id)}
                            <label
                                class="flex items-start gap-2"
                                for={`permission-${permission.id}`}
                            >
                                <Checkbox
                                    id={`permission-${permission.id}`}
                                    value={permission.id}
                                />
                                <span>
                                    {permission.name}
                                    {#if permission.description}
                                        <span
                                            class="block text-sm text-muted-foreground"
                                        >
                                            {permission.description}
                                        </span>
                                    {/if}
                                </span>
                            </label>
                        {/each}
                    </CheckboxGroup>
                {/if}
            </div>
            {#if roleEditError}
                <Alert tone="danger">{roleEditError}</Alert>
            {/if}
            <div class="flex justify-end gap-2">
                <Button
                    variant="secondary"
                    size="md"
                    type="button"
                    onclick={() => editRoleModalRef.close()}
                    disabled={savingRole}
                >
                    Cancel
                </Button>
                <Button
                    variant="default"
                    size="md"
                    type="submit"
                    disabled={savingRole ||
                        (!roleMetadataChanged &&
                            (rolePermissionsLoading ||
                                rolePermissionsError !== null))}
                >
                    {savingRole ? "Saving..." : "Save"}
                </Button>
            </div>
        </form>
    {/if}
</Dialog>

<Dialog bind:this={createPermissionModalRef} title="Create Permission">
    <form class="flex flex-col gap-4" onsubmit={onCreatePermission}>
        <FormField label="Name" required>
            {#snippet children(control)}
                <Input {...control} bind:value={permissionName} type="text" />
            {/snippet}
        </FormField>
        <FormField label="Description">
            {#snippet children(control)}
                <Textarea
                    {...control}
                    bind:value={permissionDescription}
                    rows={2}
                ></Textarea>
            {/snippet}
        </FormField>
        {#if permissionCreateError}
            <Alert tone="danger">{permissionCreateError}</Alert>
        {/if}
        <div class="flex justify-end gap-2">
            <Button
                variant="secondary"
                size="md"
                type="button"
                onclick={() => createPermissionModalRef.close()}
                disabled={creatingPermission}
            >
                Cancel
            </Button>
            <Button
                variant="default"
                size="md"
                type="submit"
                disabled={creatingPermission}
            >
                {creatingPermission ? "Creating..." : "Create permission"}
            </Button>
        </div>
    </form>
</Dialog>
