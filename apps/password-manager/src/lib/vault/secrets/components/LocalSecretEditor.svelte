<script lang="ts">
import { Pencil, Trash2 } from "@lucide/svelte";
import { Alert, Button, buttonVariants, Card, Checkbox, Dialog, FormField, Input, Select } from "@ofsdk/ui";

import { onDestroy, onMount, tick, untrack } from "svelte";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import type { AutofillItemSummary } from "$lib/extension/autofill-match";
import { listenToWorker, popupMatches } from "$lib/extension/client";
import { isExtension } from "$lib/shared/runtime";
import type { VaultHandleLike } from "$lib/vault/types";
import { type ItemSort, type ItemTypeFilter, searchItems } from "../search";
import { type Secret, secretKindLabels, secretKinds } from "../secret";
import { createLocalSecretWorkflow } from "../workflow.svelte";
import FolderControls from "./FolderControls.svelte";
import NewItemMenu from "./NewItemMenu.svelte";
import SecretDetail from "./SecretDetail.svelte";

interface Props {
    vault: VaultHandleLike;
    // Filter state (controlled by parent)
    searchText?: string;
    itemType?: ItemTypeFilter;
    favoritesOnly?: boolean;
    sort?: ItemSort;
    onSearchTextChange?: (value: string) => void;
    onItemTypeChange?: (value: ItemTypeFilter) => void;
    onFavoritesOnlyChange?: (value: boolean) => void;
    onSortChange?: (value: ItemSort) => void;
    onClearFilters?: () => void;
}

let {
    vault,
    searchText = "",
    itemType = "all",
    favoritesOnly = false,
    sort = "favorites",
    onSearchTextChange,
    onItemTypeChange,
    onFavoritesOnlyChange,
    onSortChange,
    onClearFilters
}: Props = $props();

const workflow = untrack(() => createLocalSecretWorkflow({ vault }));

onDestroy(retire);

let retired = $state(false);

export function clearFilters() {
    if (setFolderFilter("all")) onClearFilters?.();
}

const results = $derived(retired ? [] : searchItems(workflow.records, {
    text: searchText, kind: itemType, favoritesOnly, sort,
}));


let pendingDelete = $state<Secret | null>(null);
let deleteTrigger: HTMLButtonElement | null = null;
const uid = $props.id();


async function cancelDelete() {
    const trigger = deleteTrigger;
    pendingDelete = null;
    deleteTrigger = null;
    await tick();
    trigger?.focus();
}
let fillNotice = $state("");
let filling = $state(false);
let suggestions = $state.raw<AutofillItemSummary[]>([]);

onMount(() => {
    if (!isExtension || !vault.quickFill) return;
    const load = popupMatches.get(vault.quickFill);
    if (!load) return;
    let revision = 0;
    const refresh = () => {
        if (retired) return;
        const current = ++revision;
        suggestions = [];
        void load().then((items) => {
            if (!retired && current === revision) suggestions = items;
        }).catch(() => {});
    };
    const tabUpdated = (_tabId: number, { status, url }: { status?: string; url?: string }) => {
        if (status || url !== undefined) refresh();
    };
    const stop = listenToWorker(({ type }) => {
        if (type === "session:changed") refresh();
    });
    chrome.tabs.onActivated.addListener(refresh);
    chrome.tabs.onUpdated.addListener(tabUpdated);
    refresh();
    return () => {
        revision++;
        stop();
        chrome.tabs.onActivated.removeListener(refresh);
        chrome.tabs.onUpdated.removeListener(tabUpdated);
    };
});

async function quickFill(itemId: string) {
    if (retired || !vault.quickFill) return;
    filling = true;
    fillNotice = "";
    try {
        await vault.quickFill(itemId);
        fillNotice = "Login filled.";
    } catch {
        fillNotice = "Login not filled.";
    } finally {
        filling = false;
    }
}
const searchId = `${uid}-search`;
let detailTrigger: HTMLButtonElement | undefined;
const detail = $derived(workflow.editor ? null : workflow.detail);
const folderChoices = $derived.by(() => {
    const folders = workflow.folders;
    const totals = new Map<string, number>();
    const indices = new Map<string, number>();
    for (const { name } of folders) totals.set(name, (totals.get(name) ?? 0) + 1);
    return folders.map((folder) => {
        const { name } = folder;
        const index = (indices.get(name) ?? 0) + 1;
        indices.set(name, index);
        const label = (totals.get(name) ?? 0) > 1 ? `${name} (${index})` : name === "Unfiled" ? "Unfiled (folder)" : name;
        return { ...folder, label };
    });
});
let folderControls = $state<ReturnType<typeof FolderControls>>();

export function hasUnsavedChanges() { return workflow.dirty || workflow.busy || !!folderControls?.dirty(); }
export function folders() { return folderChoices; }
export function folderFilter() { return workflow.folderFilter; }
export function setFolderFilter(id: string) {
    if (id === workflow.folderFilter) return true;
    if (!workflow.canEdit) return false;
    if (folderControls?.dirty() && !window.confirm("Discard unsaved changes?")) return false;
    folderControls?.retire();
    workflow.setFolderFilter(id);
    return true;
}
export function retire() {
    retired = true;
    onClearFilters?.();
    pendingDelete = null;
    deleteTrigger = null;
    folderControls?.retire();
    workflow.dispose();
}

async function closeDetails() {
    const trigger = detailTrigger;
    detailTrigger = undefined;
    workflow.open(null);
    await tick();
    (trigger?.isConnected ? trigger : document.getElementById(`${searchId}-text`))?.focus();
}

function navigate(action: () => void) {
    if ((workflow.dirty || folderControls?.dirty()) && !window.confirm("Discard unsaved changes?")) return;
    pendingDelete = null;
    folderControls?.retire();
    action();
}

</script>

<svelte:window onbeforeunload={(event) => {
    if (hasUnsavedChanges()) { event.preventDefault(); event.returnValue = ""; }
}} />

<div class={["grid grid-cols-1 items-start gap-4", detail && "lg:grid-cols-[minmax(0,1fr)_minmax(0,1.2fr)]"]}>
    <Card title="Items" description="Stored locally in your encrypted vault.">
        {#snippet actions()}
            <Button variant="secondary" size="md" type="button" disabled={!workflow.canRefresh} onclick={() => navigate(() => void workflow.refresh())}>Refresh</Button>
            <NewItemMenu disabled={!workflow.canEdit} onselect={(kind) => navigate(() => goto(resolve(`/vault/new?kind=${kind}`)))} />
            {/snippet}
        {#if !retired}
            {#if suggestions.length}
                <section class="mb-4" aria-labelledby={`${uid}-autofill`}>
                    <h2 id={`${uid}-autofill`} class="text-sm font-semibold">Autofill</h2>
                    <ul class="flex list-none flex-col gap-2 p-0">
                        {#each suggestions as item (item.id)}
                            <li class="flex items-center justify-between gap-2 rounded-xl border bg-card px-4 py-3">
                                <div class="min-w-0 wrap-anywhere">
                                    <p class="font-medium">{item.name}</p>
                                    {#if item.username}<p class="text-sm text-muted-foreground">{item.username}</p>{/if}
                                </div>
                                <Button variant="secondary" size="sm" type="button" disabled={filling} aria-label={`Fill: ${item.name}`} onclick={() => quickFill(item.id)}>Fill</Button>
                            </li>
                        {/each}
                    </ul>
                </section>
            {/if}
            <div class="mb-4">
                <FormField id={`${searchId}-text`} label="Search items" description="Search names, usernames, websites, notes, and custom-field names.">
                    {#snippet children(control)}
                        <Input {...control} type="search" autocomplete="off" spellcheck="false"
                            value={searchText} disabled={workflow.loading || !!workflow.loadError}
                            oninput={(e) => onSearchTextChange?.(e.currentTarget.value)} />
                    {/snippet}
                </FormField>
            </div>
            <details class="mb-4 rounded-lg border px-3 lg:hidden">
                <summary class="cursor-pointer py-3 text-sm font-medium">Filters and sort{#if workflow.folderFilter !== "all" || itemType !== "all" || favoritesOnly} · Filters active{/if}</summary>
                <fieldset aria-label="Filters and sort" class="flex min-w-0 flex-wrap items-end gap-3 pb-3 [&>div]:min-w-0 [&>div]:max-w-full" disabled={workflow.loading || !!workflow.loadError}>
                <FormField id={`${searchId}-folder`} label="Folder">
                    {#snippet children(control)}
                        <Select {...control} class="max-w-full" value={workflow.folderFilter} onchange={(e) => {
                                                    if (!setFolderFilter(e.currentTarget.value)) e.currentTarget.value = workflow.folderFilter;
                                                }}>
                            <option value="all">All folders</option>
                            <option value="unfiled">Unfiled</option>
                            {#each folderChoices as folder (folder.id)}
                                <option value={folder.id}>{folder.label}</option>
                            {/each}
                        </Select>
                    {/snippet}
                </FormField>
                <FormField id={`${searchId}-type`} label="Item type">
                    {#snippet children(control)}
                        <Select {...control} value={itemType} onchange={(e) => onItemTypeChange?.(e.currentTarget.value as ItemTypeFilter)}>
                            <option value="all">All types</option>
                            {#each secretKinds as kind (kind)}
                                <option value={kind}>{secretKindLabels[kind]}</option>
                            {/each}
                        </Select>
                    {/snippet}
                </FormField>
                <label class="flex items-center gap-2 text-sm text-foreground" for={`${searchId}-favorites`}>
                    <Checkbox id={`${searchId}-favorites`} checked={favoritesOnly} onCheckedChange={(checked) => onFavoritesOnlyChange?.(checked === true)} /> Favorites only
                </label>
                <FormField id={`${searchId}-sort`} label="Sort items">
                    {#snippet children(control)}
                        <Select {...control} value={sort} onchange={(e) => onSortChange?.(e.currentTarget.value as ItemSort)}>
                            <option value="favorites">Favorites first, then name</option>
                            <option value="nameAsc">Name (A–Z)</option>
                            <option value="nameDesc">Name (Z–A)</option>
                            <option value="updatedDesc">Recently updated</option>
                            <option value="createdDesc">Recently created</option>
                        </Select>
                    {/snippet}
                </FormField>
                {#if results.length > 0}
                    <Button variant="secondary" size="md" type="button" onclick={clearFilters}>Clear filters</Button>
                {/if}
                </fieldset>
            </details>
        {/if}
        {#if workflow.refreshing}
            <p role="status">Refreshing items…</p>
        {/if}
        {#if workflow.loadError}
            <Alert tone="danger" title="Vault unavailable">{workflow.loadError}</Alert>
        {:else if workflow.loading}
            <p role="status">Loading items…</p>
        {:else}
            {#if workflow.error}
                <Alert tone="danger" title="Action failed">{workflow.error}</Alert>
            {/if}
            {#if workflow.busy && !workflow.refreshing}
                <p role="status">Saving changes…</p>
            {:else if workflow.notice}
                <Alert tone="success">{workflow.notice}</Alert>
            {/if}
            {#if isExtension}<p role="status">{fillNotice}</p>{/if}
            <FolderControls bind:this={folderControls} {workflow} {navigate} />
            {#if pendingDelete}
                <Dialog title="Move to Trash?" open onclose={cancelDelete}>
                    <p class="text-foreground">Move {pendingDelete.name} to Trash? You can restore it later.</p>
                    <div class="flex gap-2 justify-end">
                        <Button variant="secondary" size="md" type="button" disabled={!workflow.canEdit} onclick={cancelDelete}>Cancel</Button>
                        <Button variant="primary" size="md" type="button" disabled={!workflow.canEdit} onclick={async () => { const value = pendingDelete; pendingDelete = null; deleteTrigger = null; if (value) await workflow.delete(value); await tick(); document.getElementById(`${searchId}-text`)?.focus(); }}>Confirm delete</Button>
                    </div>
                </Dialog>
            {/if}
            {#if results.length === 0}
                <div class="flex flex-col items-center rounded-2xl border border-dashed bg-card px-6 py-10 text-center">
                                <p class="mb-0 text-sm text-muted-foreground" role="status">{!workflow.hasItems ? "No items yet." : searchText.trim() || itemType !== "all" || favoritesOnly ? "No items match. Clear filters to show all items." : "No items in this folder view."}</p>
                {#if !workflow.hasItems}
                    <div class="mt-3 flex flex-wrap gap-2">
                        <a class={buttonVariants({ variant: "default", size: "md" })} href={resolve("/vault/new?kind=login")}>New login</a>
                    </div>
                {:else}
                    <Button variant="secondary" size="md" class="mt-4" type="button" onclick={clearFilters}>Clear filters</Button>
                {/if}
                </div>
            {:else}
                <p aria-live="polite" aria-atomic="true">{results.length} {results.length === 1 ? "item" : "items"} found.</p>
                <ul aria-label="Items" class="@container flex list-none flex-col gap-2 p-0">
                    {#each results as value (value.id)}
                        <li class="flex items-center justify-between gap-4 rounded-xl border bg-card px-4 py-3 shadow-sm transition-colors hover:border-primary/40 hover:bg-primary/5 @max-[15rem]:flex-col @max-[15rem]:items-stretch @max-[15rem]:gap-1">
                            <div class="min-w-0 flex-1">
                                <Button variant="ghost" size="md" class="h-auto min-h-9 w-full justify-start whitespace-normal px-0 text-left font-medium" type="button" disabled={!workflow.canEdit} onclick={(event) => navigate(() => { detailTrigger = event.currentTarget; workflow.open(value.id); })}>
                                    <span class="min-w-0 wrap-anywhere">{#if value.favorite}<span aria-hidden="true">★ </span>{/if}{value.name}</span>
                                </Button>
                                <p class="text-xs text-muted-foreground">{secretKindLabels[value.kind]}</p>
                                {#if value.kind === "login" && value.username}<p class="wrap-anywhere text-sm text-muted-foreground">{value.username}</p>{/if}
                                {#each value.kind === "login" ? value.uris : [] as uri (uri)}
                                    <p class="wrap-anywhere text-xs text-muted-foreground">{uri.uri}</p>
                                {/each}
                            </div>
                            <div class="flex shrink-0 items-center gap-1 @max-[15rem]:justify-end">
                                    {#if isExtension && value.kind === "login"}
                                        <Button variant="secondary" size="sm" type="button" disabled={filling} aria-label={`Fill: ${value.name}`} onclick={() => quickFill(value.id)}>Fill</Button>
                                    {/if}
                                    <Button variant="ghost" size="sm" class="p-1.5 text-muted-foreground hover:text-foreground hover:bg-accent rounded" type="button" disabled={!workflow.canEdit} aria-label={`Edit: ${value.name}`} onclick={() => navigate(() => goto(resolve(`/vault/edit/${value.id}`)))}>
                                        <Pencil class="w-4 h-4" />
                                    </Button>
                                    <Button variant="ghost" size="sm" class="p-1.5 text-muted-foreground hover:text-destructive hover:bg-destructive/10 rounded" type="button" disabled={!workflow.canEdit} aria-label={`Move to Trash: ${value.name}`} onclick={(event) => navigate(() => { workflow.open(null); deleteTrigger = event.currentTarget; pendingDelete = value; })}>
                                        <Trash2 class="w-4 h-4" />
                                    </Button>
                            </div>
                        </li>
                    {/each}
                </ul>
            {/if}
        {/if}
    </Card>

    {#if detail}
        {#key detail.id}
            <SecretDetail record={detail} canEdit={workflow.canEdit}
                onedit={() => navigate(() => goto(resolve(`/vault/edit/${detail.id}`)))} onclose={closeDetails}>
                {#snippet folderAssignment()}
                    <form class="flex flex-wrap items-end gap-2" onsubmit={(event) => {
                        event.preventDefault();
                        const destination = new FormData(event.currentTarget).get("destination");
                        if (typeof destination === "string") navigate(() => { void workflow.moveItem(detail.id, destination || null); });
                    }}>
                        <label class="flex min-w-0 max-w-full flex-col gap-1" for="move-destination">Move to folder
                            <Select id="move-destination" name="destination" class="w-full" value={detail.folderId ?? ""} disabled={!workflow.canEdit}>
                                <option value="">Unfiled</option>
                                {#each folderChoices as folder (folder.id)}
                                    <option value={folder.id}>{folder.label}</option>
                                {/each}
                            </Select>
                        </label>
                        <Button variant="secondary" size="md" type="submit" disabled={!workflow.canEdit}>Move item</Button>
                    </form>
                {/snippet}
            </SecretDetail>
        {/key}
    {/if}

</div>
