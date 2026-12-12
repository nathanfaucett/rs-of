<script lang="ts">
    import ArrowRight from "@lucide/svelte/icons/arrow-right";
    import { Page, PageHeader } from "@ofsdk/ui";
    import { resolve } from "$app/paths";
    import { managementSections } from "$lib/common/navigation";
    import type { PageProps } from "./$types";

    let { data }: PageProps = $props();
    const displayName = $derived(
        data.userInfo.name ||
            data.userInfo.preferredUsername ||
            data.userInfo.givenName ||
            data.userInfo.email ||
            "User",
    );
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

    <p class="border-t border-border pt-4 text-sm text-muted-foreground">
        Signed in as <strong class="font-medium text-foreground">
            {displayName}
        </strong>
    </p>
</Page>
