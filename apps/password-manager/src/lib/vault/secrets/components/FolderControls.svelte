<script lang="ts">

import { Button, Input } from "@ofsdk/ui";;

import { tick } from "svelte";
import type { createLocalSecretWorkflow } from "../workflow.svelte";

let { workflow, navigate }: { workflow: ReturnType<typeof createLocalSecretWorkflow>; navigate: (action: () => void) => void } = $props();
let form = $state<{ action: "create" | "rename" | "delete"; id: string; name: string } | null>(null);
const selected = $derived(workflow.folders.find((folder) => folder.id === workflow.folderFilter));
export function dirty() { return form !== null; }
let formTrigger: HTMLButtonElement | undefined;
export function retire() { form = null; formTrigger = undefined; }
function openForm(value: NonNullable<typeof form>, trigger: HTMLButtonElement) {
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
    if (trigger?.isConnected) trigger.focus();
}</script>

<section class="mb-4 flex flex-col gap-3 rounded-xl border bg-card p-3 shadow-sm" aria-label="Folders">
    <p class="mb-0 text-sm text-muted-foreground">Folders are not nested. Folders can share a name.</p>
    <div class="flex flex-wrap gap-2">
        <Button variant="secondary" size="md" type="button" disabled={!workflow.canEdit} onclick={(event) => openForm({ action: "create", id: "", name: "" }, event.currentTarget)}>New folder</Button>
        <Button variant="secondary" size="md" type="button" disabled={!workflow.canEdit || !selected} onclick={(event) => { const folder = selected; if (folder) openForm({ action: "rename", ...folder }, event.currentTarget); }}>Rename folder</Button>
        <Button variant="secondary" size="md" type="button" disabled={!workflow.canEdit || !selected} onclick={(event) => { const folder = selected; if (folder) openForm({ action: "delete", ...folder }, event.currentTarget); }}>Delete folder</Button>
    </div>
    {#if form}
        {@const current = form}
        <form class="flex flex-col gap-2" onsubmit={(event) => { event.preventDefault(); void save(); }}>
            {#if current.action === "delete"}
                <p>Delete folder {current.name}? Its direct items, including Trash, will become unfiled. No items or other folders will be deleted.</p>
            {:else}
                <label class="flex flex-col gap-1" for="folder-name-input">Folder name
                    <Input id="folder-name-input" required bind:value={current.name} disabled={!workflow.canEdit} {@attach (element) => { element.focus(); }} />
                </label>
            {/if}
            <div class="flex flex-wrap justify-end gap-2 border-t pt-3">
                <Button variant="secondary" size="md" type="button" disabled={!workflow.canEdit} {@attach (element) => { if (current.action === "delete") element.focus(); }} onclick={() => { void closeForm(); }}>Cancel folder</Button>
                <Button variant={current.action === "delete" ? "danger" : "primary"} size="md" type="submit" disabled={!workflow.canEdit}>{current.action === "delete" ? "Confirm folder delete" : "Save folder"}</Button>
            </div>
        </form>
    {/if}
</section>
