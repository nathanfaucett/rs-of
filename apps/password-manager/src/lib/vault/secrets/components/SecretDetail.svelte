<script lang="ts">
import { ExternalLink, Trash2 } from "@lucide/svelte";
import { Button, buttonVariants, Card } from "@ofsdk/ui";
import type { Snippet } from "svelte";
import { formatTimestamp } from "$lib/shared/util/timestamp";
import { type Secret, secretKindLabels, uriMatchLabels } from "../secret";
import { typedFields } from "../typed-fields";
import ProtectedValue from "./ProtectedValue.svelte";

let { record, canEdit, onedit, onclose, ondelete, folderAssignment }: {
    record: Secret;
    canEdit: boolean;
    onedit: () => void;
    onclose: () => void;
    ondelete: (trigger: HTMLButtonElement) => void;
    folderAssignment: Snippet;
} = $props();

const headingId = $props.id();
const typed = $derived(typedFields(record));

const webScheme = /^https?:\/\/[^/?#]/i;
// A name with a port needs a dot or "localhost", because `tel:911` also looks like a host and a port.
const bareHost = /^(?:(?:[\p{L}\p{M}\d-]+\.)+[\p{L}\p{M}\d-]+(?::\d+)?|localhost(?::\d+)?|[\p{L}\p{M}\d-]+)(?:[/?#]|$)/iu;

function websiteHref(value: string): string | undefined {
    if (/[\s\\\p{Cc}]/u.test(value)) return undefined;
    if (webScheme.test(value)) return URL.parse(value)?.href;
    return bareHost.test(value) ? URL.parse(`https://${value}`)?.href : undefined;
}
</script>

{#snippet timestamp(value: string)}
    {@const formatted = formatTimestamp(value)}
    {#if formatted}<time datetime={value}>{formatted}</time>{:else}Unknown{/if}
{/snippet}

<Card>
    <section class="flex min-w-0 flex-col gap-4 wrap-anywhere" aria-labelledby={headingId}>
        <div>
            <h2 id={headingId} class="text-xl font-semibold tracking-tight" tabindex="-1" {@attach (element) => { element.focus(); }}>{record.name}</h2>
            <p class="mb-0 text-sm text-muted-foreground">{secretKindLabels[record.kind]}{record.favorite ? " · Favorite" : ""}</p>
        </div>
        <div class="flex flex-wrap gap-2">
            <Button variant="default" size="md" type="button" disabled={!canEdit} onclick={onedit}>Edit</Button>
            <Button variant="secondary" size="md" type="button" disabled={!canEdit} onclick={onclose}>Close details</Button>
        </div>
        {#if record.kind === "login"}
            {#if record.username}<ProtectedValue label="Username" value={record.username} protected={false} />{/if}
            {#if record.secret}<ProtectedValue label="Password" value={record.secret} />{/if}
            {#each record.uris as uri, i (uri)}
                {@const href = websiteHref(uri.uri)}
                <div>
                    <ProtectedValue label={`Website ${i + 1}`} value={uri.uri} protected={false}>
                        {#snippet actions()}
                            {#if href}
                                <a class={[buttonVariants({ variant: "ghost", size: "icon" }), "min-h-11 min-w-11"]} {href} target="_blank" rel="noopener noreferrer"
                                    title={`Launch ${uri.uri}`}><ExternalLink class="size-5" aria-hidden="true" /><span class="sr-only">Launch {uri.uri}</span></a>
                            {/if}
                        {/snippet}
                    </ProtectedValue>
                    {#if uri.match}<p class="mb-0 text-sm text-muted-foreground">Match rule: {uriMatchLabels[uri.match]}</p>{/if}
                </div>
            {/each}
        {:else if typed}
            {#each typed.fields as [key, field] (key)}
                {#if typed.values[key]}<ProtectedValue label={field.label} value={typed.values[key]} protected={field.protected ?? false} />{/if}
            {/each}
        {/if}
        {#if record.notes}<ProtectedValue label="Notes" value={record.notes} protected={record.kind === "secureNote"} />{/if}
        {#if record.fields.length}
            <h3>Custom fields</h3>
            {#each record.fields as field, i (field)}
                <ProtectedValue label={`Custom field ${i + 1}: ${field.name}`} value={field.value} protected={field.type === "hidden"} />
            {/each}
        {/if}
        <div class="flex flex-col gap-4 border-t pt-4">
            {@render folderAssignment()}
            {#if record.history.length}
                <h3>Password history ({record.history.length})</h3>
                {#each record.history as entry, i (entry)}
                    <div>
                        <p class="mb-0 text-sm">Password changed at {@render timestamp(entry.changedAt)}</p>
                        <ProtectedValue label={`History password ${i + 1}`} value={entry.secret} />
                    </div>
                {/each}
            {/if}
            <div class="text-sm text-muted-foreground">
                <p class="mb-0">Created: {@render timestamp(record.createdAt)}</p>
                <p class="mb-0">Updated: {@render timestamp(record.updatedAt)}</p>
            </div>
            <Button variant="outline" size="lg" class="gap-2 self-start text-destructive hover:text-destructive" type="button" disabled={!canEdit}
                onclick={(event) => ondelete(event.currentTarget)}><Trash2 class="size-4" aria-hidden="true" />Move to Trash</Button>
        </div>
    </section>
</Card>
