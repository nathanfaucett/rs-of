<script lang="ts">
    import { Alert, Checkbox, FormField, Select } from "@ofsdk/ui";
    import { onMount } from "svelte";
    import type { SyncRule } from "$lib/common/state/devices.svelte";
    import {
        readAllApplications,
        readAllUsers,
    } from "$lib/common/state/directory";
    import { managementPolicyError } from "$lib/common/state/managementPolicyError";

    interface Props {
        /** Two empty lists mean everything. */
        rule: SyncRule;
        /** Whether the person chose to limit the device. */
        limited: boolean;
        disabled?: boolean;
    }

    let {
        rule = $bindable(),
        limited = $bindable(),
        disabled = false,
    }: Props = $props();

    let applications = $state.raw<{ id: string; name: string }[]>([]);
    let users = $state.raw<{ id: string; name: string }[]>([]);
    let error = $state("");

    /** Keeps chosen IDs visible after their Application or User is deleted. */
    function options(known: { id: string; name: string }[], chosen: string[]) {
        const missing = chosen.filter(
            (id) => !known.some((option) => option.id === id),
        );
        return [...known, ...missing.map((id) => ({ id, name: id }))];
    }

    const groups = $derived([
        {
            key: "applications" as const,
            title: "Applications",
            all: "No Application chosen: every Application syncs.",
            options: options(applications, rule.applications),
        },
        {
            key: "users" as const,
            title: "Users",
            all: "No User chosen: every User syncs.",
            options: options(users, rule.users),
        },
    ]);

    function choose(
        key: "applications" | "users",
        id: string,
        chosen: boolean,
    ) {
        const others = rule[key].filter((other) => other !== id);
        rule = { ...rule, [key]: chosen ? [...others, id] : others };
    }

    onMount(async () => {
        try {
            const [foundApplications, foundUsers] = await Promise.all([
                readAllApplications(),
                readAllUsers(),
            ]);
            applications = foundApplications.map(({ id, name, uri }) => ({
                id,
                name: name || uri,
            }));
            users = foundUsers.map(
                ({ sub, name, preferredUsername, email }) => ({
                    id: sub,
                    name: name || preferredUsername || email || sub,
                }),
            );
        } catch (cause) {
            error = managementPolicyError(cause, "read Applications and Users");
        }
    });
</script>

<FormField label="What this device gets">
    {#snippet children(control)}
        <Select
            {...control}
            {disabled}
            value={limited ? "limited" : "everything"}
            onchange={(event) => {
                limited = event.currentTarget.value === "limited";
            }}
        >
            <option value="everything">Everything</option>
            <option value="limited">Only chosen Applications and Users</option>
        </Select>
    {/snippet}
</FormField>

{#if limited}
    {#if error}<Alert tone="danger">{error}</Alert>{/if}
    {#each groups as group (group.key)}
        <fieldset class="rounded-lg border border-border p-3" {disabled}>
            <legend class="px-1 text-sm font-semibold">{group.title}</legend>
            <div class="flex max-h-48 flex-col gap-2 overflow-y-auto">
                {#each group.options as option (option.id)}
                    <label
                        class="flex items-center gap-2 text-sm"
                        for="rule-{group.key}-{option.id}"
                    >
                        <Checkbox
                            id="rule-{group.key}-{option.id}"
                            checked={rule[group.key].includes(option.id)}
                            {disabled}
                            onCheckedChange={(checked) =>
                                choose(group.key, option.id, checked === true)}
                        />
                        {option.name}
                    </label>
                {/each}
            </div>
            {#if rule[group.key].length === 0}
                <p class="mt-2 mb-0 text-sm text-muted-foreground">
                    {group.all}
                </p>
            {/if}
        </fieldset>
    {/each}
{:else}
    <p class="mb-0 text-sm text-muted-foreground">
        This includes all accounts, password hashes and permissions, and
        encrypted sign-in keys. Choose it only for a device that you trust
        with all data and accounts.
    </p>
{/if}
