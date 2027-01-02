<script lang="ts">
    import ArrowRight from "@lucide/svelte/icons/arrow-right";
    import { Button, Page, PageHeader } from "@ofsdk/ui";
    import { goto } from "$app/navigation";
    import { resolve } from "$app/paths";
    import { managementSections } from "$lib/common/navigation";
    import { idpApi } from "$lib/common/state/idpClient.svelte";
    import { clearOidcSession } from "$lib/common/state/oidc.svelte";
    import type { PageProps } from "./$types";

    let { data }: PageProps = $props();
    const displayName = $derived(
        data.userInfo.name ||
            data.userInfo.preferredUsername ||
            data.userInfo.givenName ||
            data.userInfo.email ||
            "User",
    );

    let rotating = $state(false);
    let rotationFailed = $state(false);

    async function rotateIssuerKey() {
        if (rotating || !window.confirm("Rotate the issuer key and sign everyone out immediately?")) return;
        rotating = true;
        rotationFailed = false;
        try {
            await idpApi.rotateIssuerKey();
        } catch {
            rotationFailed = true;
            rotating = false;
            return;
        }
        clearOidcSession();
        await goto(resolve("/signin"));
    }
</script>

<Page>
    <PageHeader
        title="Dashboard"
        description="Choose what to manage in this Installation."
    />

    <section aria-labelledby="manage-heading" class="space-y-3">
        <h2
            id="manage-heading"
            class="text-sm font-semibold text-muted-foreground"
        >
            Manage Installation
        </h2>
        <div class="grid gap-3 sm:grid-cols-2">
            {#each managementSections as section (section.path)}
                <a
                    class="flex items-start gap-3 rounded-xl border border-border bg-card p-4 no-underline hover:border-ring hover:bg-accent/40 sm:p-5"
                    href={resolve(section.path)}
                >
                    <span
                        class="grid size-10 shrink-0 place-items-center rounded-lg bg-accent text-accent-foreground"
                    >
                        <section.icon size={20} aria-hidden="true" />
                    </span>
                    <div class="min-w-0 flex-1">
                        <h3 class="font-semibold">{section.label}</h3>
                        <p class="mt-1 text-sm text-muted-foreground">
                            {section.description}
                        </p>
                    </div>
                    <ArrowRight
                        size={17}
                        class="mt-1 shrink-0 text-muted-foreground"
                        aria-hidden="true"
                    />
                </a>
            {/each}
        </div>
    </section>

    <section aria-labelledby="issuer-heading" class="space-y-3">
        <h2 id="issuer-heading" class="font-semibold">Issuer signing key</h2>
        <p class="text-sm text-muted-foreground">
            Rotating the issuer key signs everyone out immediately, including you.
            All applications will require a new sign-in.
        </p>
        <Button type="button" variant="warning" disabled={rotating} onclick={rotateIssuerKey}>
            {rotating ? "Rotating…" : "Rotate issuer key"}
        </Button>
        {#if rotationFailed}
            <p role="alert">Could not confirm rotation. Check your permissions and sign in again before retrying.</p>
        {/if}
    </section>

    <p class="border-t border-border pt-4 text-sm text-muted-foreground">
        Signed in as <strong class="font-medium text-foreground">
            {displayName}
        </strong>
    </p>
</Page>
