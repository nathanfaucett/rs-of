<script lang="ts">
import { Alert, Button, Card, Checkbox, FormField, Input, Select, Textarea } from "@ofsdk/ui";

import { onDestroy, untrack } from "svelte";
import { beforeNavigate } from "$app/navigation";
import { notifications } from "$lib/shared/state/notifications.svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import type { VaultHandleLike } from "$lib/vault/types";
import { generatePassword } from "../generate-password";
import type { EditableKind } from "../secret-draft";
import { typedFields } from "../typed-fields";
import { createLocalSecretWorkflow } from "../workflow.svelte";
import PasswordInput from "./PasswordInput.svelte";

interface Props {
    vault: VaultHandleLike;
    kind?: EditableKind;
    recordId?: string | null;
    onSaved: (id: string) => void;
    onCancel: () => void;
    onMissing?: () => void;
}

let { vault, kind = "login", recordId, onSaved, onCancel, onMissing }: Props = $props();

/** Writes a new password into the draft and mirrors it into the confirmation field. */
function generateForLogin() {
    const editor = workflow.editor;
    if (editor?.draft.kind !== "login") return "";
    const generated = generatePassword();
    editor.draft.secret = generated;
    editor.confirmPassword = generated;
    return generated;
}

const sessionVault = untrack(() => vault);
const workflow = createLocalSecretWorkflow({ vault: sessionVault });

function isCurrentSession() {
    return active && vaultStateModule.vaultData?.vault === sessionVault;
}

beforeNavigate((navigation) => {
    if (!isCurrentSession()) return;
    if (navigation.willUnload) {
        if (workflow.dirty) navigation.cancel();
    } else if (workflow.busy || (workflow.dirty && !window.confirm("Discard unsaved changes?"))) {
        navigation.cancel();
    }
});
let active = true;
onDestroy(() => {
    active = false;
    workflow.dispose();
});

let initialized = false;

$effect(() => {
    if (initialized || workflow.loading || workflow.loadError) return;
    initialized = true;
    // Seed the editor once so later commit refreshes do not replace an in-progress draft.
    untrack(() => {
        const item = recordId ? workflow.records.find((value) => value.id === recordId) : null;
        if (recordId && !item) onMissing?.();
        else workflow.edit(item ?? null, kind);
    });
});

async function handleSave() {
    if (!isCurrentSession() || !workflow.editor || vaultStateModule.vaultData?.inactivity.check()) return;
    const saved = await workflow.save(workflow.editor.draft);
    if (saved && isCurrentSession() && !vaultStateModule.vaultData?.inactivity.check()) {
        notifications.add("Item saved", "success");
        onSaved(saved);
    }
}

</script>

{#if workflow.loadError}
    <Alert tone="danger">{workflow.loadError}</Alert>
{:else if workflow.loading}
    <div class="flex items-center justify-center h-64">
        <p class="text-muted-foreground">Loading item...</p>
    </div>
{:else}
    {#if workflow.editor}
        {@const editor = workflow.editor}
        {@const draft = editor.draft}
        {@const typed = typedFields(draft)}
        <Card>
            <form class="flex flex-col gap-6" onsubmit={(event) => { event.preventDefault(); void handleSave(); }}>
                <FormField id="name" label="Name" required>
                    {#snippet children(control)}
                        <Input {...control} {@attach (element) => element?.focus()} bind:value={draft.name} autocomplete="off" disabled={!workflow.canEdit} />
                    {/snippet}
                </FormField>
                {#if draft.kind === "login"}
                    {@const loginDraft = draft as import("../secret-draft").LoginDraft}
                    <FormField id="username" label="Username">
                        {#snippet children(control)}
                            <Input {...control} bind:value={loginDraft.username} autocomplete="off" disabled={!workflow.canEdit} />
                        {/snippet}
                    </FormField>
                    <FormField id="secret" label="Password">
                        {#snippet children(control)}
                            <PasswordInput {...control} label="Password" bind:value={loginDraft.secret} autocomplete="new-password" disabled={!workflow.canEdit} onGenerate={generateForLogin} />
                        {/snippet}
                    </FormField>
                    {#if loginDraft.secret}
                        <FormField id="confirm-secret" label="Confirm password" required>
                            {#snippet children(control)}
                                <PasswordInput {...control} label="Confirm password" bind:value={editor.confirmPassword} autocomplete="new-password" disabled={!workflow.canEdit} onGenerate={generateForLogin} />
                            {/snippet}
                        </FormField>
                    {/if}
                    <fieldset class="flex min-w-0 flex-col gap-3" disabled={!workflow.canEdit}>
                        <legend class="text-sm font-medium">Websites</legend>
                        {#each draft.uris as uri, i (uri)}
                            <div class="flex flex-wrap items-end gap-2">
                                <FormField id={`uri-${i}`} label={`Website ${i + 1}`}>
                                    {#snippet children(control)}
                                        <Input {...control} bind:value={uri.uri} placeholder="https://example.com" />
                                    {/snippet}
                                </FormField>
                                <FormField id={`match-${i}`} label={`Match rule ${i + 1}`}>
                                    {#snippet children(control)}
                                        <Select {...control} bind:value={uri.match}>
                                            <option value={null}>No rule</option>
                                            <option value="domain">Domain</option>
                                            <option value="host">Host</option>
                                            <option value="startsWith">Starts with</option>
                                            <option value="exact">Exact</option>
                                            <option value="regex">Regex</option>
                                            <option value="never">Never</option>
                                        </Select>
                                    {/snippet}
                                </FormField>
                                <Button variant="ghost" size="md" class="text-destructive" type="button" aria-label={`Remove website ${i + 1}`} onclick={() => draft.uris.splice(i, 1)}>
                                    <svg class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18" /><line x1="6" y1="6" x2="18" y2="18" /></svg>
                                </Button>
                            </div>
                        {/each}
                        <Button variant="secondary" size="md" class="self-start" type="button" onclick={() => draft.uris.push({ uri: "", match: null })}>
                            <svg class="w-4 h-4 mr-1" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="12" y1="5" x2="12" y2="19" /><line x1="5" y1="12" x2="19" y2="12" /></svg>Add website
                        </Button>
                    </fieldset>
            {:else if typed}
                {#each typed.fields as [key, field] (key)}
                    <FormField id={`typed-${key}`} label={field.label} required={field.required}>
                        {#snippet children(control)}
                            {#if field.protected}
                                <PasswordInput {...control} label={field.label} rows={field.rows} disabled={!workflow.canEdit}
                                    bind:value={() => typed.values[key] ?? "", (value) => { typed.values[key] = value; }} />
                            {:else}
                                <Input {...control} autocomplete="off" disabled={!workflow.canEdit}
                                    bind:value={() => typed.values[key] ?? "", (value) => { typed.values[key] = value; }} />
                            {/if}
                        {/snippet}
                    </FormField>
                {/each}
            {/if}
            <fieldset class="flex min-w-0 flex-col gap-3" disabled={!workflow.canEdit}>
                <legend class="text-sm font-medium">Custom fields</legend>
                {#each draft.fields as field, i (field)}

                    <div class="flex flex-wrap items-end gap-2">
                        <FormField id={`field-name-${i}`} label={`Field name ${i + 1}`} required>
                            {#snippet children(control)}
                                <Input {...control} bind:value={field.name} />
                            {/snippet}
                        </FormField>
                        <FormField id={`field-type-${i}`} label={`Field type ${i + 1}`}>
                            {#snippet children(control)}
                                <Select {...control} value={field.type} onchange={(event) => {
                                                                    const type = event.currentTarget.value;
                                                                    if (type !== "text" && type !== "hidden" && type !== "boolean") return;
                                                                    if (field.type === "hidden" && type !== "hidden") {
                                                                        if (field.value && !window.confirm("Changing this field type clears its value from this draft. Continue?")) {
                                                                            event.currentTarget.value = field.type;
                                                                            return;
                                                                        }
                                                                        field.value = "";
                                                                    }
                                                                    field.type = type;
                                                                }}>
                                    <option value="text">Text</option>
                                    <option value="hidden">Hidden</option>
                                    <option value="boolean">Boolean</option>
                                </Select>
                            {/snippet}
                        </FormField>
                        <FormField id={`field-value-${i}`} label={`Field value ${i + 1}`}>
                            {#snippet children(control)}
                                {#if field.type === "boolean"}
                                    <Select {...control} bind:value={field.value}>
                                        {#if field.value !== "true" && field.value !== "false"}
                                            <option value={field.value} disabled>{field.value || "Select True or False"}</option>
                                        {/if}
                                        <option value="true">True</option>
                                        <option value="false">False</option>
                                    </Select>
                                {:else if field.type === "hidden"}
                                    <PasswordInput {...control} label={`Field value ${i + 1}`} bind:value={field.value} />
                                {:else}
                                    <Input {...control} bind:value={field.value} type="text" autocomplete="off" />
                                {/if}
                            {/snippet}
                        </FormField>
                        <Button variant="ghost" size="md" class="text-destructive" type="button" aria-label={`Remove custom field ${i + 1}`} onclick={() => draft.fields.splice(i, 1)}>
                            <svg class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18" /><line x1="6" y1="6" x2="18" y2="18" /></svg>
                        </Button>
                    </div>
                {/each}
                <Button variant="secondary" size="md" class="self-start" type="button" onclick={() => draft.fields.push({ name: "", value: "", type: "text" })}>
                    <svg class="w-4 h-4 mr-1" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="12" y1="5" x2="12" y2="19" /><line x1="5" y1="12" x2="19" y2="12" /></svg>Add custom field
                </Button>
            </fieldset>
            <FormField id="notes" label="Notes">
                {#snippet children(control)}
                    {#if draft.kind === "secureNote" && editor.record}
                        <PasswordInput {...control} label="Notes" bind:value={draft.notes} rows={3} disabled={!workflow.canEdit} />
                    {:else}
                        <Textarea {...control} bind:value={draft.notes} rows={3} disabled={!workflow.canEdit}
                            autocomplete="off" spellcheck="false" autocapitalize="off"></Textarea>
                    {/if}
                {/snippet}
            </FormField>
            <label class="flex items-center gap-2 text-sm text-foreground" for="favorite">
                <Checkbox id="favorite" bind:checked={draft.favorite} disabled={!workflow.canEdit} />
                <span>Favorite</span>
            </label>
            {#if workflow.error}
                <Alert tone="danger" title="Error">{workflow.error}</Alert>
            {/if}
            <div class="flex flex-wrap justify-end gap-2 border-t pt-4">
                <Button variant="secondary" size="md" type="button" disabled={!workflow.canEdit} onclick={onCancel}>
                    Cancel
                </Button>
                <Button variant="default" size="md" type="submit" disabled={!workflow.canEdit || workflow.busy}>
                    {workflow.busy ? "Saving…" : (editor.record ? "Save changes" : "Create item")}
                </Button>
            </div>
            </form>
        </Card>
    {:else}
        <div class="flex items-center justify-center h-64">
            <p class="text-muted-foreground">Initializing editor...</p>
        </div>
    {/if}
{/if}
