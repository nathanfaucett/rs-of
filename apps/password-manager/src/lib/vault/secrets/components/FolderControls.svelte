<script lang="ts">

import { FolderKanban, Plus, Settings } from "@lucide/svelte";
import { Button, buttonVariants, Dialog, DropdownMenu, Input } from "@ofsdk/ui";

import { tick } from "svelte";
import type { createLocalSecretWorkflow } from "../workflow.svelte";

let { workflow, navigate, folders, onselect }: {
    workflow: ReturnType<typeof createLocalSecretWorkflow>;
    navigate: (action: () => void) => void;
    folders: { id: string; name: string; label: string }[];
    onselect: (id: string) => void;
} = $props();
const folderActions = [
    { value: "rename", label: "Rename folder" },
    { value: "delete", label: "Delete folder", danger: true },
];
const choices = $derived([
    { id: "all", name: "All items", label: "All items" },
    { id: "unfiled", name: "Unfiled", label: "Unfiled" },
    ...folders,
]);
let form = $state<{ action: "create" | "rename" | "delete"; id: string; name: string } | null>(null);
let addButton = $state<HTMLButtonElement>();
export function dirty() { return form !== null; }
let formTrigger: HTMLElement | undefined;
export function retire() { form = null; formTrigger = undefined; }
function openForm(value: NonNullable<typeof form>, trigger: HTMLElement) {
    navigate(() => { workflow.cancel(); form = value; formTrigger = trigger; });
}
async function save() {
    if (!form) return;
    const value = form;
    if (value.action === "create") await workflow.createFolder(value.name);
    else if (value.action === "rename") await workflow.renameFolder(value.id, value.name);
    else await workflow.deleteFolder(value.id);
    if (!workflow.error) await closeForm();
}
async function closeForm() {
    const trigger = formTrigger;
    retire();
    await tick();
    (trigger?.isConnected ? trigger : addButton)?.focus();
}
</script>

<section aria-label="Folders" class="flex min-w-0 flex-col gap-1">
    <div class="flex items-center justify-between gap-2">
        <h3 class="px-2 text-xs font-medium text-muted-foreground">Folders</h3>
        <Button variant="ghost" size="icon" type="button" aria-label="New folder" title="New folder"
            bind:element={addButton} disabled={!workflow.canEdit}
            onclick={(event) => openForm({ action: "create", id: "", name: "" }, event.currentTarget)}>
            <Plus class="size-4" aria-hidden="true" />
        </Button>
    </div>
    <div class="flex max-h-48 flex-col gap-0.5 overflow-y-auto">
        {#each choices as folder (folder.id)}
            <div class="flex min-w-0 items-center">
                <button
                class="flex min-w-0 flex-1 items-center gap-2 rounded-lg px-2 py-1.5 text-left text-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring text-foreground transition-colors hover:bg-accent hover:text-accent-foreground aria-pressed:bg-accent aria-pressed:text-accent-foreground"
                type="button"
                onclick={() => onselect(folder.id)}
                aria-pressed={workflow.folderFilter === folder.id}
                >
                <span class="flex size-5 shrink-0 items-center justify-center text-muted-foreground">
                <FolderKanban class="size-4" aria-hidden="true" />
                </span>
                <span class="min-w-0 flex-1 wrap-anywhere">{folder.label}</span>
                {#if workflow.folderFilter === folder.id}
                <span class="text-primary" aria-hidden="true">✓</span>
                {/if}
                </button>
                {#if folder.id !== "all" && folder.id !== "unfiled" && workflow.canEdit}
                    <DropdownMenu items={folderActions} label={`Actions for ${folder.label}`}
                        class={`${buttonVariants({ variant: "ghost", size: "icon" })} shrink-0 text-muted-foreground`}
                        onselect={(action, trigger) => {
                            if (action === "rename" || action === "delete") openForm({ action, id: folder.id, name: folder.name }, trigger);
                        }}>
                        {#snippet trigger()}<Settings class="size-4" aria-hidden="true" />{/snippet}
                    </DropdownMenu>
                {/if}
            </div>
        {/each}
        {#if folders.length === 0}<p class="px-2 py-1 text-xs text-muted-foreground">No folders yet</p>{/if}
    </div>
    <p class="px-2 text-xs text-muted-foreground">Folders are not nested. Folders can share a name.</p>
    {#if form}
        {@const current = form}
        {#snippet fields()}
        <form class="flex flex-col gap-2" onsubmit={(event) => { event.preventDefault(); void save(); }}>
            {#if current.action === "delete"}
                <p class="wrap-anywhere">Delete folder {current.name}? Its direct items, including Trash, will become unfiled. No items or other folders will be deleted.</p>
            {:else}
                <label class="flex flex-col gap-1" for="folder-name-input">Folder name
                    <Input id="folder-name-input" required bind:value={current.name} disabled={!workflow.canEdit} {@attach (element) => { element.focus(); }} />
                </label>
            {/if}
            {#if workflow.error}
                <p class={["text-sm text-destructive", current.action === "create" && "lg:hidden"]} role="alert">{workflow.error}</p>
            {/if}
            <div class="flex flex-wrap justify-end gap-2 border-t pt-3">
                <Button variant="secondary" size="sm" type="button" disabled={!workflow.canEdit} {@attach (element) => { if (current.action === "delete") element.focus(); }} onclick={() => { void closeForm(); }}>Cancel folder</Button>
                <Button variant={current.action === "delete" ? "destructive" : "default"} size="sm" type="submit" disabled={!workflow.canEdit}>{current.action === "delete" ? "Confirm folder delete" : "Save folder"}</Button>
            </div>
        </form>
        {/snippet}
        {#if current.action === "create"}
            {@render fields()}
        {:else}
            <Dialog title={current.action === "rename" ? "Rename folder" : "Delete folder"} open onclose={() => { void closeForm(); }}>
                {@render fields()}
            </Dialog>
        {/if}
    {/if}
</section>
