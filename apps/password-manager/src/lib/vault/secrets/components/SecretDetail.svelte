<script lang="ts">
import { Button, buttonVariants, Card } from "@ofsdk/ui";

import type { Snippet } from "svelte";
import { formatTimestamp } from "$lib/shared/util/timestamp";
import { type Secret, secretKindLabels } from "../secret";
import { typedFields } from "../typed-fields";
import ProtectedValue from "./ProtectedValue.svelte";

let { record, canEdit, onedit, onclose, folderAssignment }: {
    record: Secret;
    canEdit: boolean;
    onedit: () => void;
    onclose: () => void;
    folderAssignment: Snippet;
} = $props();

const typed = $derived(typedFields(record));

function websiteHref(value: string): string | undefined {
    if (!/^https?:\/\/[^/?#]/i.test(value) || /[\s\\\p{Cc}]/u.test(value)) return undefined;
    try {
        return new URL(value).href;
    } catch {
        return undefined;
    }
}
</script>

{#snippet timestamp(value: string)}
    {@const formatted = formatTimestamp(value)}
    {#if formatted}<time datetime={value}>{formatted}</time>{:else}Unknown{/if}
{/snippet}

<Card title="Item details" description="Use Edit to change item fields.">
    <div class="flex min-w-0 flex-col gap-4 wrap-anywhere">
        <h2 class="text-xl font-semibold tracking-tight" tabindex="-1" {@attach (element) => { element.focus(); }}>{record.name}</h2>
        <div class="flex flex-wrap gap-2">
            <Button variant="primary" size="md" type="button" disabled={!canEdit} onclick={onedit}>Edit</Button>
            <Button variant="secondary" size="md" type="button" disabled={!canEdit} onclick={onclose}>Close details</Button>
        </div>
        {@render folderAssignment()}
        <p class="mb-0 border-t pt-3 text-sm text-muted-foreground">
            {secretKindLabels[record.kind]} · {record.favorite ? "Favorite" : "Not a favorite"}
        </p>
        {#if record.kind === "login"}
            <ProtectedValue label="Username" value={record.username} protected={false} />
            <ProtectedValue label="Password" value={record.secret} />
            <h3>Websites</h3>
            {#each record.uris as uri, i (uri)}
                {@const href = websiteHref(uri.uri)}
                <ProtectedValue label={`Website ${i + 1}`} value={uri.uri} protected={false}>
                    {#snippet actions()}
                        {#if href}
                            <a class={buttonVariants({ variant: "secondary", size: "md" })} {href} target="_blank" rel="noopener noreferrer"
                                aria-label={`Launch ${uri.uri}`}>Launch</a>
                        {/if}
                    {/snippet}
                </ProtectedValue>
                <p>Match rule: {uri.match ?? "Default (inherited)"}</p>
            {:else}<p>No websites.</p>{/each}
        {:else if typed}
            {#each typed.fields as [key, field] (key)}
                <ProtectedValue label={field.label} value={typed.values[key]} protected={field.protected ?? false} />
            {/each}
        {/if}
        <ProtectedValue label="Notes" value={record.notes} protected={record.kind === "secureNote"} />
        <h3>Custom fields</h3>
        {#each record.fields as field, i (field)}
            <ProtectedValue label={`Custom field ${i + 1}: ${field.name}`} value={field.value} protected={field.type === "hidden"} />
            <p>Field type: {field.type}</p>
        {:else}<p>No custom fields.</p>{/each}
        <h3>Password history ({record.history.length})</h3>
        {#each record.history as entry, i (entry)}
            <p>Password changed at {@render timestamp(entry.changedAt)}</p>
            <ProtectedValue label={`History password ${i + 1}`} value={entry.secret} />
        {:else}<p>No password history.</p>{/each}
        <p>Created: {@render timestamp(record.createdAt)}</p>
        <p>Updated: {@render timestamp(record.updatedAt)}</p>
    </div>
</Card>
