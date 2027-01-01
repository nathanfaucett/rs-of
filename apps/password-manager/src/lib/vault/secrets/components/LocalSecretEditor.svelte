<script lang="ts">
import { KeyRound, Pencil, User } from "@lucide/svelte";
import { Alert, Button, buttonVariants, Dialog, FormField, Input, Select } from "@ofsdk/ui";

import { onDestroy, onMount, tick, untrack } from "svelte";
import { Virtualizer } from "virtua/svelte";
import { afterNavigate, goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import type { AutofillItemSummary } from "$lib/extension/autofill-match";
import { listenToWorker, popupMatches } from "$lib/extension/client";
import { isExtension } from "$lib/shared/runtime";
import { leavePage } from "$lib/shared/state/leave-page";
import LocalOnlyNotice from "$lib/vault/components/LocalOnlyNotice.svelte";
import type { VaultHandleLike } from "$lib/vault/types";
import type { createFilterState } from "../filter-state.svelte";
import { ITEM_PARAMETER, itemPage, reportMissingItem } from "../item-page";
import { searchItems } from "../search";
import { type Secret, secretKindLabels } from "../secret";
import { createLocalSecretWorkflow } from "../workflow.svelte";
import CopyButton from "./CopyButton.svelte";
import FilterSidebar from "./FilterSidebar.svelte";
import FolderControls from "./FolderControls.svelte";
import NewItemMenu from "./NewItemMenu.svelte";
import SecretDetail from "./SecretDetail.svelte";

interface Props {
    vault: VaultHandleLike;
    filters: ReturnType<typeof createFilterState>;
}

let { vault, filters }: Props = $props();

const workflow = untrack(() => createLocalSecretWorkflow({ vault, filters }));

onDestroy(retire);

let retired = $state(false);

function clearFilters() {
    if (setFolderFilter("all")) filters.clearFilters();
}

const results = $derived(retired ? [] : searchItems(workflow.records, {
    text: filters.searchText, folder: filters.folder, kind: filters.itemType, favoritesOnly: filters.favoritesOnly, sort: filters.sort,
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

async function confirmDelete() {
    const value = pendingDelete;
    const trigger = deleteTrigger;
    pendingDelete = null;
    deleteTrigger = null;
    if (value) await workflow.delete(value);
    await tick();
    (workflow.error && trigger?.isConnected ? trigger : document.getElementById(`${searchId}-text`))?.focus();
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
const itemButtonId = (id: string) => `${uid}-item-${id}`;
let resultsRegion = $state<HTMLElement>();
let resultsHeaderHeight = $state(0);
// The list keeps this row and the rows next to it in the page. The row does not lose focus when it is
// out of the view, and the Tab key finds the next row before the list scrolls.
let focusedId = $state<string | null>(null);
const focusedIndex = $derived(results.findIndex(({ id }) => id === focusedId));
const keptIndexes = $derived(focusedIndex < 0 ? [] : [focusedIndex - 1, focusedIndex, focusedIndex + 1]);
const openId = $derived(page.url.searchParams.get(ITEM_PARAMETER));
const detail = $derived(openId === null ? null : workflow.item(openId));
const missingId = $derived(detail === null ? openId : null);
let shownId: string | undefined;

$effect(() => {
    if (detail) shownId = detail.id;
    if (missingId === null) return;
    // An item that was open until now went to Trash. The User did not ask for a missing item.
    const wasOpen = missingId === shownId;
    // Untracked, because a new notification reads the list that it changes.
    untrack(() => {
        if (!wasOpen) reportMissingItem();
        leavePage(resolve("/vault"));
    });
});

afterNavigate(async ({ from, to }) => {
    // Back closes the dialog with the item that it is about.
    pendingDelete = null;
    deleteTrigger = null;
    const closedId = from?.route.id === to?.route.id ? from?.url.searchParams.get(ITEM_PARAMETER) : null;
    if (!closedId || openId !== null) return;
    await focusItem(closedId);
});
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
let filtersOpen = $state(false);
let folderControls = $state<ReturnType<typeof FolderControls>>();

export function hasUnsavedChanges() { return workflow.dirty || workflow.busy || !!folderControls?.dirty(); }
function setFolderFilter(id: string) {
    if (id === workflow.folderFilter) return true;
    if (!workflow.canEdit) return false;
    if (folderControls?.dirty() && !window.confirm("Discard unsaved changes?")) return false;
    folderControls?.retire();
    workflow.setFolderFilter(id);
    return true;
}
export function retire() {
    retired = true;
    pendingDelete = null;
    deleteTrigger = null;
    folderControls?.retire();
    workflow.dispose();
}

async function focusItem(id: string) {
    focusedId = id;
    await tick();
    const button = document.getElementById(itemButtonId(id));
    if (!button) return document.getElementById(`${searchId}-text`)?.focus();
    button.focus();
    // The row moves while the list measures the rows around it. Keep it in the view until its place is
    // stable, or until the User moves focus. `scrollToIndex` of the list would also undo what the User does next.
    const row = button.closest<HTMLElement>('[role="listitem"]');
    for (let stableFrames = 0; row && stableFrames < 3 && document.activeElement === button;) {
        const place = row.offsetTop;
        row.scrollIntoView({ block: "nearest" });
        await new Promise(requestAnimationFrame);
        stableFrames = row.offsetTop === place ? stableFrames + 1 : 0;
    }
}

function openItem(id: string) {
    workflow.cancel();
    void goto(itemPage(id), { replaceState: openId !== null });
}

// Another page takes the place of the open item, so that one Back always returns to the list.
function openEditor(address: string, itemId?: string) {
    void goto(address, { replaceState: openId !== null && openId !== itemId });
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

{#snippet actionStatus()}
    {#if workflow.error}
        <Alert tone="danger" title="Action failed">{workflow.error}</Alert>
    {/if}
    {#if workflow.busy && !workflow.refreshing}
        <p role="status">Saving changes…</p>
    {:else if workflow.notice}
        <Alert tone="success">{workflow.notice}</Alert>
    {/if}
{/snippet}

<div class="grid h-full min-h-0 min-w-0 grid-cols-[minmax(0,1fr)] grid-rows-[auto_minmax(0,1fr)] gap-3 lg:grid-cols-[16rem_minmax(0,1fr)] lg:gap-x-6">
    <div class="flex min-w-0 flex-wrap items-end gap-2 lg:col-start-2">
        <div class="min-w-0 flex-[1_1_12rem]">
            <FormField id={`${searchId}-text`} label="Search items">
                {#snippet children(control)}
                    <Input {...control} type="search" autocomplete="off" spellcheck="false"
                        placeholder="Name, username, website, or notes"
                        value={filters.searchText} disabled={workflow.loading || !!workflow.loadError}
                        oninput={(e) => filters.searchText = e.currentTarget.value} />
                {/snippet}
            </FormField>
        </div>
        <Button variant="secondary" size="md" type="button" class="lg:hidden"
            aria-controls={`${uid}-filters`} aria-expanded={filtersOpen}
            onclick={() => filtersOpen = !filtersOpen}>Filters and sort{filters.activeCount ? ` (${filters.activeCount} active)` : ""}</Button>
        <Button variant="secondary" size="md" type="button" disabled={!workflow.canRefresh} onclick={() => navigate(() => void workflow.refresh())}>Refresh</Button>
        <NewItemMenu disabled={!workflow.canEdit} onselect={(kind) => navigate(() => openEditor(resolve(`/vault/new?kind=${kind}`)))} />
    </div>

    <aside id={`${uid}-filters`} aria-label="Filters"
        class={["col-start-1 row-start-2 min-h-0 min-w-0 overflow-y-auto overscroll-contain lg:row-span-2 lg:row-start-1 lg:block", !filtersOpen && "hidden"]}>
        <FilterSidebar folderFilter={workflow.folderFilter} searchText={filters.searchText} itemType={filters.itemType}
            favoritesOnly={filters.favoritesOnly} sort={filters.sort}
            onItemTypeChange={(value) => filters.itemType = value}
            onFavoritesOnlyChange={(value) => filters.favoritesOnly = value} onSortChange={(value) => filters.sort = value}
            onClearFilters={clearFilters}>
            {#snippet folderActions()}
                <FolderControls bind:this={folderControls} {workflow} {navigate} folders={folderChoices} onselect={setFolderFilter} />
            {/snippet}
        </FilterSidebar>
    </aside>

    <div class={["col-start-1 row-start-2 grid min-h-0 min-w-0 grid-cols-[minmax(0,1fr)] grid-rows-[minmax(0,1fr)] gap-4 overflow-hidden lg:col-start-2", filtersOpen && "max-lg:hidden", detail && "lg:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]"]}>
    <section bind:this={resultsRegion} aria-label="Vault results" class={["min-h-0 min-w-0 overflow-y-auto overscroll-contain rounded-xl border bg-card px-3 pb-3", detail && "max-lg:hidden"]}>
        <div class="flow-root pt-3" bind:offsetHeight={resultsHeaderHeight}>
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
            {#if workflow.hasItems}
                <LocalOnlyNotice vaultId={vault.id} hidden={!!filters.searchText.trim()} ondismiss={() => document.getElementById(`${searchId}-text`)?.focus()} />
            {/if}
        {#if workflow.refreshing}
            <p role="status">Refreshing items…</p>
        {/if}
        {#if workflow.loadError}
            <Alert tone="danger" title="Vault unavailable">{workflow.loadError}</Alert>
        {:else if workflow.loading}
            <p role="status">Loading items…</p>
        {:else}
            {#if !detail}{@render actionStatus()}{/if}
            {#if isExtension}<p role="status">{fillNotice}</p>{/if}
            {#if results.length === 0}
                <div class="flex flex-col items-center rounded-2xl border border-dashed bg-card px-6 py-10 text-center">
                                <p class="mb-0 text-sm text-muted-foreground" role="status">{!workflow.hasItems ? "No items yet." : filters.searchText.trim() || filters.itemType !== "all" || filters.favoritesOnly ? "No items match. Clear filters to show all items." : "No items in this folder view."}</p>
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
            {/if}
        {/if}
        </div>
        {#if results.length}
            <!-- biome-ignore lint/a11y/useSemanticElements: The virtual list puts a sizing element between the list and its rows. HTML does not permit that in a `ul`. -->
            <div role="list" aria-label="Items" class="@container">
                <Virtualizer data={results} getKey={({ id }) => id} scrollRef={resultsRegion}
                    startMargin={resultsHeaderHeight} keepMounted={keptIndexes}
                    itemProps={({ item, index }) => ({
                        role: "listitem",
                        "aria-posinset": index + 1,
                        "aria-setsize": results.length,
                        onfocusin: () => { focusedId = item.id; },
                        // The list hides a row until it has a height. A hidden row cannot get focus.
                        style: keptIndexes.includes(index) ? { visibility: "visible" } : undefined,
                    })}>
                    {#snippet children(value)}
                        <div class="relative mb-2.5 flex items-center justify-between gap-4 rounded-xl border bg-card px-4 py-3 shadow-sm transition-colors hover:border-primary/40 hover:bg-primary/5 @max-md:flex-col @max-md:items-stretch @max-md:gap-1">
                            <div class="min-w-0 flex-1">
                                <Button id={itemButtonId(value.id)} variant="ghost" size="md" class="h-auto min-h-9 w-full justify-start whitespace-normal px-0 text-left font-medium" type="button" disabled={!workflow.canEdit} onclick={() => navigate(() => openItem(value.id))}>
                                    <span class="min-w-0 wrap-anywhere">{#if value.favorite}<span aria-hidden="true">★ </span>{/if}{value.name}</span>
                                </Button>
                                <p class="text-xs text-muted-foreground">{secretKindLabels[value.kind]}</p>
                                {#if value.kind === "login" && value.username}<p class="wrap-anywhere text-sm text-muted-foreground">{value.username}</p>{/if}
                                {#each value.kind === "login" ? value.uris : [] as uri (uri)}
                                    <p class="wrap-anywhere text-xs text-muted-foreground">{uri.uri}</p>
                                {/each}
                            </div>
                            <div class="flex shrink-0 items-center gap-1 @max-md:flex-wrap @max-md:justify-end">
                                    {#if value.kind === "login"}
                                        <!-- Each message has its own row edge, so that one does not cover the other. -->
                                        {#if value.username}<CopyButton label={`username: ${value.name}`} value={value.username} secret={false} icon={User} messageClass="-top-2.5 right-2" />{/if}
                                        {#if value.secret}<CopyButton label={`password: ${value.name}`} value={value.secret} secret icon={KeyRound} messageClass="-bottom-2.5 right-2" />{/if}
                                    {/if}
                                    {#if isExtension && value.kind === "login"}
                                        <Button variant="secondary" size="sm" type="button" disabled={filling} aria-label={`Fill: ${value.name}`} onclick={() => quickFill(value.id)}>Fill</Button>
                                    {/if}
                                    <Button variant="ghost" size="sm" class="p-1.5 text-muted-foreground hover:text-foreground hover:bg-accent rounded" type="button" disabled={!workflow.canEdit} aria-label={`Edit: ${value.name}`} onclick={() => navigate(() => openEditor(resolve(`/vault/edit/${value.id}`), value.id))}>
                                        <Pencil class="w-4 h-4" />
                                    </Button>
                            </div>
                        </div>
                    {/snippet}
                </Virtualizer>
            </div>
        {/if}
    </section>

    {#if detail}
        <div class="flex min-h-0 min-w-0 flex-col gap-3">
        <!-- Narrow screens hide the results, and details scroll. Keep the action result in view. -->
        {@render actionStatus()}
        <div class="min-h-0 min-w-0 flex-1 overflow-y-auto overscroll-contain">
        {#key detail.id}
            <SecretDetail record={detail} canEdit={workflow.canEdit}
                onedit={() => navigate(() => openEditor(resolve(`/vault/edit/${detail.id}`), detail.id))} onclose={() => leavePage(resolve("/vault"))}
                ondelete={(trigger) => navigate(() => { deleteTrigger = trigger; pendingDelete = detail; })}>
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
                        <!-- A disabled button loses keyboard focus, so this one stays enabled while it works. -->
                        <Button variant="secondary" size="md" type="submit" disabled={!workflow.canEdit && !workflow.busy} aria-busy={workflow.busy}>Move item</Button>
                    </form>
                {/snippet}
            </SecretDetail>
        {/key}
        </div>
        </div>
    {/if}

</div>
</div>

{#if pendingDelete}
    <Dialog title="Move to Trash?" open onclose={cancelDelete}>
        <p class="text-foreground">Move {pendingDelete.name} to Trash? You can restore it later.</p>
        <div class="flex gap-2 justify-end">
            <Button variant="secondary" size="md" type="button" disabled={!workflow.canEdit} onclick={cancelDelete}>Cancel</Button>
            <Button variant="default" size="md" type="button" disabled={!workflow.canEdit} onclick={confirmDelete}>Move to Trash</Button>
        </div>
    </Dialog>
{/if}
