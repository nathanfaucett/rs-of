<script lang="ts">
import { Lock } from "@lucide/svelte";
import { Alert, Button, buttonVariants, Card, FormField, focusFirstInvalid, Input, Page, PageHeader } from "@ofsdk/ui";
import { isRedirect } from "@sveltejs/kit";
import { onMount, tick } from "svelte";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { application } from "$lib/auth/application.svelte";
import { inviteNextStep } from "$lib/auth/invites";
import { errorMessage } from "$lib/shared/messages";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import { WRONG_MASTER_PASSWORD } from "$lib/user-identity";
import MasterPasswordField from "$lib/vault/components/MasterPasswordField.svelte";
import NewMasterPassword from "$lib/vault/components/NewMasterPassword.svelte";
import SharedVaultInvites from "$lib/vault/components/SharedVaultInvites.svelte";
import { ACCOUNT_PASSWORD_CONFLICT } from "$lib/vault/session";
import { LOCAL_IDENTITY_SUBJECT } from "$lib/vault/storage/local-shared-vaults";
import type { VaultIdentity } from "$lib/vault/vault";

let password = $state("");
let newPassword = $state<NewMasterPassword>();
let name = $state("");
let error = $state("");
let passwordIssue = $state<string>();
let vaultsHeading = $state<HTMLHeadingElement>();
let busy = $state(false);
let unlocked = $state(false);
let sessionVaults = $state<VaultIdentity[]>([]);
let creating = $state<"local" | "account">();
const view = $derived(vaultStateModule.state);
const nextStep = $derived(
    view.status === "select-vault" ? inviteNextStep(application.invites, view.vaults.some(vaultStateModule.isAccountVault)) : undefined
);
const switching = $derived(page.url.searchParams.has("switch") && vaultStateModule.canSwitchVaults());
const setupPending = $derived(
    view.status === "setup" && application.isAuthenticated && application.accountRestore !== "ready"
);
const title = $derived(creating && vaultStateModule.profileUnlocked ? "Create vault" : switching ? "Switch vault"
    : view.status === "locked" ? "Unlock Password Manager"
    : view.status === "setup" && !setupPending ? "Create master password"
    : "Password Manager");
const vaults = $derived(
    (view.status === "select-vault" ? view.vaults : sessionVaults).filter((identity) =>
        vaultStateModule.canOpenVault(identity) &&
        (!vaultStateModule.accountConflict || (identity.subject ?? LOCAL_IDENTITY_SUBJECT) === LOCAL_IDENTITY_SUBJECT)
    )
);

// Only the page that unlocked opens the vault, and only before the User chooses.
const opensOnlyVault = $derived(
    unlocked && view.status === "select-vault" && vaultStateModule.hasOnlyVault &&
    application.inviteWaiting === false && application.vaultListFinal(view.vaults)
);

$effect(() => {
    if (opensOnlyVault && !busy) void run(openOnlyVault, "Could not open the vault. Try again.");
});

onMount(() => {
    if (switching) {
        void refreshSwitchList();
        return vaultStateModule.subscribeToCommits(() => void refreshSwitchList());
    }
    if (vaultStateModule.canSwitchVaults()) void vaultStateModule.lockVault();
    else void vaultStateModule.init();
    return undefined;
});

async function refreshSwitchList() {
    if (!switching) return;
    try {
        sessionVaults = await vaultStateModule.refreshVaults();
    } catch (cause) {
        error = errorMessage(cause, "Could not load your vaults. Reload the page to try again.");
    }
}

async function run(action: () => Promise<void>, failure: string) {
    if (busy) return;
    error = "";
    busy = true;
    try {
        await action();
    } catch (cause) {
        if (isRedirect(cause)) throw cause;
        error = errorMessage(cause, failure);
    } finally {
        busy = false;
    }
}

async function openOnlyVault() {
    try {
        await vaultStateModule.openOnlyVault();
    } finally {
        unlocked = false;
    }
}

function selectVault(identity: VaultIdentity) {
    unlocked = false;
    void run(() => vaultStateModule.selectVault(identity), "Could not open the vault. Try again.");
}

async function submitPassword(setup: boolean, form: HTMLFormElement) {
    if (busy) return;
    let valid = true;
    passwordIssue = undefined;
    await run(async () => {
        if (setup) {
            valid = (await newPassword?.validate()) ?? false;
            if (!valid) return;
            await vaultStateModule.setupMasterPassword(password);
        } else {
            try {
                await vaultStateModule.unlockProfile(password);
            } catch (cause) {
                const text = errorMessage(cause, "");
                if (text !== WRONG_MASTER_PASSWORD) throw cause;
                passwordIssue = text;
                valid = false;
                return;
            }
            unlocked = true;
        }
        password = "";
    }, setup ? "Could not create the master password. Try again." : "Could not unlock Password Manager. Try again.");
    if (!valid) return focusFirstInvalid(form);
    await tick();
    // The vault list takes the place of the form that had the focus.
    vaultsHeading?.focus();
}

function submitVault() {
    void run(async () => {
        if (creating === "account") await application.createAccountVault(name);
        else {
            await vaultStateModule.createVault(name);
            void application.refreshVaultSync();
        }
        creating = undefined;
        name = "";
    }, "Could not create the vault. Try again.");
}

function startCreation(kind: "local" | "account") {
    error = "";
    name = "";
    unlocked = false;
    creating = kind;
}
</script>

<svelte:head><title>{title === "Password Manager" ? title : `${title} | Password Manager`}</title></svelte:head>

<a href="#main-content" class="sr-only focus:not-sr-only focus:fixed focus:left-4 focus:top-4 focus:z-50 focus:rounded-lg focus:bg-card focus:p-3">Skip to content</a>
<main id="main-content" tabindex="-1" class="min-h-0 grow overflow-auto px-2 py-6 sm:py-10">
    <Page width="narrow">
        {#if view.status === "loading"}
            <p role="status">Loading…</p>
        {:else if view.status === "error"}
            <Alert tone="danger" title="Error">{view.message}</Alert>
            <Button variant="secondary" type="button" onclick={vaultStateModule.showVaultSelector}>Try again</Button>
        {:else if view.status !== "unlocked" || switching}
            {#if !switching}
                <span class="grid size-12 place-items-center rounded-xl bg-primary text-primary-foreground"><Lock class="size-6" aria-hidden="true" /></span>
            {/if}
            <PageHeader
                title={title}
                description={view.status === "setup" && !setupPending ? "Your data stays on this device unless you set up sync. Use one master password to unlock your vaults. Keep it safe. It cannot be reset." : undefined}
            />
            {#if application.logoutError}<Alert tone="danger">{application.logoutError}</Alert>{/if}
            {#if error}<Alert tone="danger">{error}</Alert>{/if}
            {#if vaultStateModule.accountConflict && error !== ACCOUNT_PASSWORD_CONFLICT}
                <Alert tone="danger">{ACCOUNT_PASSWORD_CONFLICT}</Alert>
            {/if}
            {#if application.isAuthenticated}
                {#if application.accountRestore === "ready"}
                    <p role="status" aria-label="Account vaults ready">Account vaults ready.</p>
                {:else if application.accountRestore === "checking"}
                    <p role="status">Restoring account vaults…</p>
                {:else}
                    <Alert tone="danger">Could not restore your account vaults. You can still open the vaults on this device. Check your connection, then try again.</Alert>
                    <Button variant="secondary" type="button" onclick={() => void application.restoreAccountVaults()}>Retry account restore</Button>
                {/if}
            {/if}
            {#if (view.status === "setup" && !setupPending) || view.status === "locked"}
                {@const setup = view.status === "setup"}
                <Card>
                    <form class="flex flex-col gap-4" {@attach (form) => form.querySelector("input")?.focus()} onsubmit={(event) => { event.preventDefault(); void submitPassword(setup, event.currentTarget); }} oninput={() => { passwordIssue = undefined; }}>
                        {#if setup}
                            <NewMasterPassword bind:this={newPassword} bind:value={password} label="Master password" confirmLabel="Confirm master password" readOnly={busy} />
                        {:else}
                            <MasterPasswordField id="password" label="Master password" toggleLabel="master password" autocomplete="current-password" bind:value={password} issue={passwordIssue} readOnly={busy} />
                        {/if}
                        <div class="flex flex-wrap gap-2">
                            <!-- A disabled button loses keyboard focus, so this one stays enabled while it works. -->
                            <Button variant="default" type="submit" aria-busy={busy}>
                                {setup ? (busy ? "Creating…" : "Create master password") : (busy ? "Unlocking…" : "Unlock")}
                            </Button>
                        </div>
                    </form>
                </Card>
            {:else if opensOnlyVault}
                <p role="status">Opening vault…</p>
            {:else if view.status === "select-vault" || switching}
                {#if !switching && nextStep}
                    <Alert tone="info" title="Shared vault">{nextStep}</Alert>
                {/if}
                {#if creating}
                    <Card title={creating === "account" ? "Create an account vault" : "Create a local vault"}>
                        <form class="flex flex-col gap-4" onsubmit={(event) => { event.preventDefault(); submitVault(); }}>
                            <FormField id="vault-name" label="Vault name" description="This name is visible to your Sync Server if you sync." required>
                                {#snippet children(control)}
                                    <Input {...control} {@attach (element) => element.focus()} bind:value={name} type="text" disabled={busy} />
                                {/snippet}
                            </FormField>
                            <div class="flex flex-wrap gap-2">
                                <Button variant="secondary" type="button" disabled={busy} onclick={() => { creating = undefined; error = ""; }}>Cancel</Button>
                                <Button variant="default" type="submit" disabled={busy}>{busy ? "Creating…" : "Create vault"}</Button>
                            </div>
                        </form>
                    </Card>
                {:else}
                    <Card title="Your vaults" bind:heading={vaultsHeading}>
                        <div class="grid gap-3">
                            {#each vaults as identity (`${identity.databaseName}:${identity.id}`)}
                                <Button
                                    variant="secondary" type="button" class="h-auto min-h-10 justify-start whitespace-normal break-all text-left"
                                    disabled={busy}
                                    onclick={() => selectVault(identity)}>
                                    {identity.label}
                                    {#if vaults.some((other) => other.id !== identity.id && other.label === identity.label)}
                                        <span class="text-xs text-muted-foreground">ID: {identity.id}</span>
                                    {/if}
                                </Button>
                            {/each}
                            <div class="flex flex-wrap gap-2">
                                <Button variant="default" type="button" disabled={busy} onclick={() => startCreation("local")}>Create new vault</Button>
                                {#if application.isAuthenticated}
                                    <Button variant="secondary" type="button" disabled={busy || application.accountRestore !== "ready" || vaultStateModule.accountConflict} onclick={() => startCreation("account")}>Create account vault</Button>
                                {/if}
                                <Button variant="secondary" type="button" onclick={() => void vaultStateModule.lockVault()}>Lock vault</Button>
                            </div>
                        </div>
                    </Card>
                    {#if switching && application.isAuthenticated}
                        <SharedVaultInvites vaults={sessionVaults} />
                    {/if}
                {/if}
            {/if}
            {#if !switching && (!creating || !vaultStateModule.profileUnlocked)}
                <div><a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/settings")}>Sync and devices</a></div>
            {/if}
        {/if}
    </Page>
</main>
