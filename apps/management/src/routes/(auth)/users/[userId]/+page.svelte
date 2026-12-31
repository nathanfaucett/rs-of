<script lang="ts">
    import {
        ResponseError,
        type UpdateUserInfoRequest,
        type UserInfo,
    } from "@ofsdk/idp-client";
    import { Alert, Button, Card, Dialog, FormField, Input, Page, PageHeader } from "@ofsdk/ui";

    import { onMount } from "svelte";
    import * as v from "valibot";
    import { goto } from "$app/navigation";
    import { resolve } from "$app/paths";
    import { page } from "$app/state";
    import {
        type Consent,
        idpAdministration,
    } from "$lib/common/state/idpAdministration";
    import { idpApi } from "$lib/common/state/idpClient.svelte";
    import { notifications } from "$lib/common/state/notifications.svelte";
    import UserRoles from "./UserRoles.svelte";
    import UserSecurity from "./UserSecurity.svelte";

    const parsedUserId = page.params.userId;

    let loading = $state(false);
    let error = $state<string | null>(null);
    let user = $state<UserInfo | null>(null);
    let consentsLoading = $state(false);
    let consentsError = $state<string | null>(null);
    let consents = $state<Consent[]>([]);
    let revokingConsentId = $state<string | null>(null);

    let editModalRef: Dialog;
    let editName = $state("");
    let editGivenName = $state("");
    let editFamilyName = $state("");
    let editEmail = $state("");
    let editPhoneNumber = $state("");
    let editLocale = $state("");
    let saving = $state(false);
    let saveError = $state<string | null>(null);

    // Delete confirmation
    let deleteModalRef: Dialog;
    let deleting = $state(false);

    // Reset password
    let resetPasswordModalRef: Dialog;
    let resettingPassword = $state(false);
    let resetPasswordDraft = $state("");
    let passwordReset = $state(false);
    let resetError = $state<string | null>(null);
    const emailSchema = v.pipe(v.string(), v.email());
    const resetDestination = $derived(
        v.is(emailSchema, user?.email) ? user.email : null,
    );

    async function loadConsents() {
        if (!parsedUserId) {
            return;
        }

        consentsLoading = true;
        consentsError = null;
        try {
            consents = await idpAdministration.listConsents({
                userId: parsedUserId,
                offset: 0,
                limit: 100,
            });
        } catch (cause) {
            console.error(cause);
            consentsError =
                cause instanceof Error
                    ? cause.message
                    : "Failed to load user consents";
            notifications.add("Failed to load user consents", "error");
        } finally {
            consentsLoading = false;
        }
    }

    async function loadUser() {
        if (!parsedUserId) {
            error = "Invalid user ID";
            return;
        }

        loading = true;
        error = null;
        try {
            user = await idpApi.getUser({
                userId: parsedUserId,
            });
            if (user) {
                editName = user.name ?? "";
                editGivenName = user.givenName ?? "";
                editFamilyName = user.familyName ?? "";
                editEmail = user.email ?? "";
                editPhoneNumber = user.phoneNumber ?? "";
                editLocale = user.locale ?? "";
            }
            void loadConsents();
        } catch (cause) {
            console.error(cause);
            error =
                cause instanceof Error ? cause.message : "Failed to load user";
            notifications.add("Failed to load user", "error");
        } finally {
            loading = false;
        }
    }

    function startEdit() {
        saveError = null;
        if (user) {
            editName = user.name ?? "";
            editGivenName = user.givenName ?? "";
            editFamilyName = user.familyName ?? "";
            editEmail = user.email ?? "";
            editPhoneNumber = user.phoneNumber ?? "";
            editLocale = user.locale ?? "";
        }
        editModalRef.show();
    }

    function cancelEdit() {
        saveError = null;
        editModalRef.close();
        if (user) {
            editName = user.name ?? "";
            editGivenName = user.givenName ?? "";
            editFamilyName = user.familyName ?? "";
            editEmail = user.email ?? "";
            editPhoneNumber = user.phoneNumber ?? "";
            editLocale = user.locale ?? "";
        }
    }

    async function saveEdit() {
        if (!parsedUserId || !user) return;
        saving = true;
        saveError = null;
        try {
            const updates: UpdateUserInfoRequest = {};
            if (editName !== (user.name ?? "")) updates.name = editName || null;
            if (editGivenName !== (user.givenName ?? ""))
                updates.givenName = editGivenName || null;
            if (editFamilyName !== (user.familyName ?? ""))
                updates.familyName = editFamilyName || null;
            if (editEmail !== (user.email ?? ""))
                updates.email = editEmail || null;
            if (editPhoneNumber !== (user.phoneNumber ?? ""))
                updates.phoneNumber = editPhoneNumber || null;
            if (editLocale !== (user.locale ?? ""))
                updates.locale = editLocale || null;

            if (Object.keys(updates).length > 0) {
                await idpApi.updateUser({
                    userId: parsedUserId,
                    updateUserInfoRequest: updates,
                });
                notifications.add("User updated", "success");
            }
            editModalRef.close();
            await loadUser();
        } catch (cause) {
            console.error(cause);
            saveError =
                cause instanceof Error
                    ? cause.message
                    : "Failed to update user";
            notifications.add("Failed to update user", "error");
        } finally {
            saving = false;
        }
    }

    function confirmDelete() {
        deleteModalRef?.show();
    }

    async function deleteUser() {
        if (!parsedUserId || !user) return;
        deleting = true;
        try {
            await idpApi.deleteUser({ userId: parsedUserId });
            notifications.add("User deleted", "success");
            deleteModalRef?.close();
            await goto(resolve("/users"));
        } catch (cause) {
            console.error(cause);
            notifications.add("Failed to delete user", "error");
        } finally {
            deleting = false;
        }
    }

    function confirmResetPassword() {
        if (!resettingPassword) {
            passwordReset = false;
            resetError = null;
        }
        resetPasswordDraft = "";
        resetPasswordModalRef?.show();
    }

    function resetFailure(cause: unknown): string {
        if (cause instanceof ResponseError) {
            switch (cause.response.status) {
                case 400:
                    return "The IdP rejected the request. Check the new password and try again.";
                case 401:
                    return "Sign in again to reset this password.";
                case 403:
                    return "You do not have permission to reset passwords.";
                case 404:
                    return "This User was not found. Return to Users and select an existing account.";
                default:
                    return "The IdP did not confirm the reset. Verify the password with the User before trying again.";
            }
        }
        return "Could not confirm the reset. Check the connection before trying again.";
    }

    async function resetPassword(event: SubmitEvent) {
        event.preventDefault();
        if (
            !parsedUserId ||
            !resetDestination ||
            resettingPassword ||
            passwordReset
        )
            return;
        const password = resetPasswordDraft;
        if (password.length < 8 || !password.trim()) {
            resetError =
                "Enter at least 8 characters. A password cannot contain only spaces.";
            return;
        }
        resettingPassword = true;
        resetError = null;
        try {
            await idpApi.resetPassword({
                userId: parsedUserId,
                resetPassword: { password },
            });
            resetPasswordDraft = "";
            passwordReset = true;
        } catch (cause) {
            resetError = resetFailure(cause);
        } finally {
            resettingPassword = false;
        }
    }

    async function onRevokeConsent(consent: Consent) {
        if (!parsedUserId) {
            return;
        }

        if (!confirm(`Revoke consent for ${consent.clientId}?`)) {
            return;
        }

        revokingConsentId = consent.id;
        try {
            await idpApi.revokeConsent({
                userId: parsedUserId,
                consentId: consent.id,
            });
            notifications.add("Consent revoked", "success");
            await loadConsents();
        } catch (cause) {
            console.error(cause);
            notifications.add("Failed to revoke consent", "error");
        } finally {
            revokingConsentId = null;
        }
    }

    onMount(() => {
        void loadUser();
    });
</script>

<svelte:head>
    <title
        >{(user?.sub === page.params.userId &&
            (user?.name || user?.email || user?.preferredUsername)) ||
            page.params.userId} — User — of</title
    >
</svelte:head>

<Page>
    <PageHeader title="User Detail">
        {#snippet actions()}
            <div class="flex flex-wrap items-center gap-2">
                {#if user}
                    <Button variant="secondary" size="md" type="button" onclick={startEdit}>
                        Edit
                    </Button>
                    <Button variant="secondary" size="md" type="button" onclick={confirmResetPassword}>
                        Reset password
                    </Button>
                    <Button variant="destructive" size="md" type="button" onclick={confirmDelete}>
                        Delete
                    </Button>
                {/if}
            </div>
        {/snippet}
    </PageHeader>

    {#if error}
        <Alert tone="danger">{error}</Alert>
    {:else if loading && !user}
        <Card tone="subtle">Loading user...</Card>
    {:else if user}
        <Card title="Profile">
            <p class="mb-0"><strong>Sub:</strong> {user.sub}</p>
            <p class="mb-0"><strong>Name:</strong> {user.name ?? "-"}</p>
            <p class="mb-0">
                <strong>Given name:</strong>
                {user.givenName ?? "-"}
            </p>
            <p class="mb-0">
                <strong>Family name:</strong>
                {user.familyName ?? "-"}
            </p>
            <p class="mb-0"><strong>Email:</strong> {user.email ?? "-"}</p>
            <p class="mb-0">
                <strong>Phone:</strong>
                {user.phoneNumber ?? "-"}
            </p>
            <p class="mb-0"><strong>Locale:</strong> {user.locale ?? "-"}</p>
        </Card>

        <UserSecurity {user} />

        {#key user.sub}
            <UserRoles userId={user.sub} />
        {/key}

        <Card title="Consents">
            {#if consentsError}
                <Alert tone="danger">{consentsError}</Alert>
            {:else if consentsLoading}
                <Card tone="subtle">Loading consents...</Card>
            {:else if consents.length === 0}
                <Card tone="subtle">No consents found.</Card>
            {:else}
                <div
                    class="overflow-x-auto rounded-xl border border-border bg-card"
                >
                    <table class="table">
                        <thead>
                            <tr>
                                <th>Client ID</th>
                                <th>Scope</th>
                                <th>Redirect URI</th>
                                <th>Actions</th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each consents as consent (consent.id)}
                                <tr>
                                    <td data-label="Client ID">
                                        {consent.clientId}
                                    </td>
                                    <td data-label="Scope">{consent.scope}</td>
                                    <td
                                        data-label="Redirect URI"
                                        class="break-all"
                                    >
                                        {consent.redirectUri}
                                    </td>
                                    <td data-label="Actions">
                                        <Button variant="destructive" size="md" type="button" onclick={() => onRevokeConsent(consent)} disabled={revokingConsentId !== null}>
                                            {revokingConsentId === consent.id
                                                ? "Revoking..."
                                                : "Revoke"}
                                        </Button>
                                    </td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                </div>
            {/if}
        </Card>
    {/if}

    <Dialog bind:this={editModalRef} title="Edit Profile">
        <form
            class="flex flex-col gap-4"
            onsubmit={(event) => {
                event.preventDefault();
                void saveEdit();
            }}
        >
            <FormField label="Name">
                {#snippet children(control)}
                    <Input bind:value={editName} type="text" {...control} />
                {/snippet}
            </FormField>
            <FormField label="Given name">
                {#snippet children(control)}
                    <Input
                        bind:value={editGivenName}
                        type="text"
                        {...control}
                    />
                {/snippet}
            </FormField>
            <FormField label="Family name">
                {#snippet children(control)}
                    <Input
                        bind:value={editFamilyName}
                        type="text"
                        {...control}
                    />
                {/snippet}
            </FormField>
            <FormField label="Email">
                {#snippet children(control)}
                    <Input bind:value={editEmail} type="email" {...control} />
                {/snippet}
            </FormField>
            <FormField label="Phone number">
                {#snippet children(control)}
                    <Input
                        bind:value={editPhoneNumber}
                        type="tel"
                        {...control}
                    />
                {/snippet}
            </FormField>
            <FormField label="Locale">
                {#snippet children(control)}
                    <Input bind:value={editLocale} type="text" {...control} />
                {/snippet}
            </FormField>
            {#if saveError}<Alert tone="danger">{saveError}</Alert>{/if}
            <div class="flex justify-end gap-2">
                <Button variant="secondary" size="md" type="button" onclick={cancelEdit} disabled={saving}>
                    Cancel
                </Button>
                <Button variant="default" size="md" type="submit" disabled={saving}>
                    {saving ? "Saving..." : "Save"}
                </Button>
            </div>
        </form>
    </Dialog>

    <Dialog bind:this={deleteModalRef} title="Delete User">
        <div class="flex flex-col gap-4">
            <p class="mb-0">
                Are you sure you want to delete user <strong>
                    {user?.sub}
                </strong>? This action cannot be undone.
            </p>
            <form method="dialog" class="flex justify-end gap-2">
                <Button variant="secondary" size="md" type="button" onclick={() => deleteModalRef?.close()}>
                    Cancel
                </Button>
                <Button variant="destructive" size="md" type="submit" onclick={deleteUser} disabled={deleting}>
                    {deleting ? "Deleting..." : "Delete"}
                </Button>
            </form>
        </div>
    </Dialog>

    <Dialog
        bind:this={resetPasswordModalRef}
        title="Reset Password"
        onclose={() => (resetPasswordDraft = "")}
    >
        <form class="flex flex-col gap-4" onsubmit={resetPassword}>
            {#if resetDestination}
                <p class="mb-0">
                    Password handoff: <strong>{resetDestination}</strong>. No
                    email is sent. Share the new password securely yourself.
                </p>
                {#if !passwordReset}
                    <FormField
                        label="New password"
                        description="Use at least 8 characters."
                        required
                    >
                        {#snippet children(control)}
                            <Input
                               
                                type="password"
                                autocomplete="new-password"
                                bind:value={resetPasswordDraft}
                                minlength={8}
                                disabled={resettingPassword}
                                {...control}
                            />
                        {/snippet}
                    </FormField>
                {/if}
            {:else}
                <p class="mb-0">
                    This User has no valid email address for password handoff.
                </p>
            {/if}
            {#if passwordReset}
                <Alert tone="success">
                    Password changed on this IdP. No email was sent.
                </Alert>
            {:else if resetError}
                <Alert tone="danger">{resetError}</Alert>
            {/if}
            <div class="flex justify-end gap-2">
                <Button variant="secondary" size="md" type="button" onclick={() => resetPasswordModalRef?.close()}>
                    {passwordReset ? "Done" : "Cancel"}
                </Button>
                {#if !passwordReset}
                    <Button variant="default" size="md" type="submit" disabled={resettingPassword || !resetDestination}>
                        {resettingPassword ? "Resetting..." : "Reset password"}
                    </Button>
                {/if}
            </div>
        </form>
    </Dialog>
</Page>
