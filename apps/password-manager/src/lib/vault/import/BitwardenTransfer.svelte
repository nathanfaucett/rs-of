<script lang="ts">
import { Button, Card, FormField, inputVariants, Select } from "@ofsdk/ui";
import { onDestroy, onMount } from "svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import type { Folder, VaultHandleLike } from "../types";
import { BITWARDEN_MAX_BYTES, BitwardenFormatError, encodeBitwardenCsv, encodeBitwardenJson, parseBitwardenCsv, parseBitwardenJson } from "./bitwarden";

let { vault, mode }: { vault: VaultHandleLike; mode: "import" | "export" } = $props();
const id = $props.id();
let format = $state<"json" | "csv">("json");
let source = $state<"file" | "paste">("file");
let files = $state<FileList>();
let pasted = $state("");
let folderId = $state("");
let folders = $state.raw<Folder[]>([]);
let folderError = $state(false);
let password = $state("");
let busy = $state(false);
let error = $state("");
let notice = $state("");
let active = true;
onDestroy(() => { active = false; });
onMount(() => {
	if (mode !== "import") return;
	const target = vault;
	void target.loadFolders().then((loaded) => {
		if (isCurrent(target)) folders = loaded;
	}, () => {
		if (isCurrent(target)) folderError = true;
	});
});

function isCurrent(target: VaultHandleLike) {
	const current = vaultStateModule.vaultData;
	return active && current?.vault === target && !current.inactivity.check();
}

async function importItems(event: SubmitEvent) {
	event.preventDefault();
	const target = vault;
	const file = source === "file" ? files?.[0] : undefined;
	if (busy || !isCurrent(target)) return;
	error = notice = "";
	if ((source === "file" && !file) || (source === "paste" && !pasted.trim())) {
		error = source === "file" ? "Choose a file to import." : "Paste the vault data to import.";
		return;
	}
	if ((file?.size ?? new Blob([pasted]).size) > BITWARDEN_MAX_BYTES) {
		error = "This import exceeds the 16 MiB limit.";
		return;
	}
	busy = true;
	let attemptedWrite = false;
	try {
		const text = file ? await file.text() : pasted;
		if (!isCurrent(target)) return;
		const snapshot = format === "csv" ? parseBitwardenCsv(text) : parseBitwardenJson(text);
		if (snapshot.items.length || snapshot.folders.length) {
			const items = folderId ? snapshot.items.map((item) => item.folderId ? item : { ...item, folderId }) : snapshot.items;
			attemptedWrite = true;
			await target.mutateItems({ folders: snapshot.folders, upsert: items });
		}
		if (!isCurrent(target)) return;
		files = undefined;
		pasted = "";
		const itemCount = snapshot.items.length;
		const folderCount = snapshot.folders.length;
		notice = itemCount || folderCount
			? `Import complete: ${itemCount} ${itemCount === 1 ? "item" : "items"}, ${folderCount} ${folderCount === 1 ? "folder" : "folders"}.`
			: "The data contains no items or folders.";
	} catch (cause) {
		if (isCurrent(target)) error = cause instanceof BitwardenFormatError ? cause.message
			: attemptedWrite ? "Import could not be confirmed. Check the vault before you try again."
			: "Could not read the vault data. Check the selected format and try again.";
	} finally {
		busy = false;
	}
}

async function exportItems(event: SubmitEvent) {
	event.preventDefault();
	const target = vault;
	if (busy || !password || !isCurrent(target)) return;
	error = notice = "";
	busy = true;
	let confirmed = false;
	try {
		const confirmation = target.confirmMasterPassword(password);
		password = "";
		await confirmation;
		if (!isCurrent(target)) return;
		confirmed = true;
		const snapshot = await target.readItems();
		if (!isCurrent(target)) return;
		const contents = format === "csv" ? encodeBitwardenCsv(snapshot) : encodeBitwardenJson(snapshot);
		const url = URL.createObjectURL(new Blob([contents], { type: format === "csv" ? "text/csv" : "application/json" }));
		const link = document.createElement("a");
		link.href = url;
		link.download = `bitwarden-export.${format}`;
		document.body.append(link);
		try { link.click(); } finally {
			link.remove();
			setTimeout(() => URL.revokeObjectURL(url), 1000);
		}
		notice = "Download requested. Check that the unencrypted file was saved.";
	} catch (cause) {
		if (isCurrent(target)) error = !confirmed ? "Could not confirm your vault master password. Check the password and try again."
			: cause instanceof BitwardenFormatError ? cause.message : "Export failed. Try again.";
	} finally {
		password = "";
		busy = false;
	}
}
</script>

<Card title={mode === "import" ? "Import items" : "Export vault"} description="Transfer personal vault data with unencrypted Bitwarden files. JSON supports logins, notes, cards, identities, and SSH keys. CSV supports only logins and notes.">
	<form class="grid gap-4" onsubmit={mode === "import" ? importItems : exportItems} aria-busy={busy}>
		<p class="break-words text-sm">{mode === "import" ? "Destination vault" : "Source vault"}: <strong>{vault.name}</strong></p>
		{#if mode === "import"}
			<FormField id={`${id}-folder`} label="Folder for unfiled items (optional)" description="Items that already have a folder keep their imported folder.">
				{#snippet children(control)}
					<Select {...control} bind:value={folderId} disabled={busy || folderError}>
						<option value="">No folder</option>
						{#each folders as folder (folder.id)}<option value={folder.id}>{folder.name}</option>{/each}
					</Select>
				{/snippet}
			</FormField>
			{#if folderError}<p role="status">Could not list existing folders. You can still import without selecting a folder.</p>{/if}
		{/if}
		<FormField id={`${id}-format`} label="File format">
			{#snippet children(control)}
				<Select {...control} bind:value={format} disabled={busy}>
					<option value="json">Bitwarden (JSON)</option>
					<option value="csv">Bitwarden (CSV)</option>
				</Select>
			{/snippet}
		</FormField>
		{#if mode === "import"}
			<FormField id={`${id}-source`} label="Import from">
				{#snippet children(control)}
					<Select {...control} bind:value={source} disabled={busy} onchange={() => { pasted = ""; files = undefined; error = notice = ""; }}>
						<option value="file">File</option>
						<option value="paste">Pasted data</option>
					</Select>
				{/snippet}
			</FormField>
			{#if source === "file"}
				<FormField id={`${id}-data`} label="Bitwarden file" description="Maximum file size: 16 MiB." issues={error ? [{ message: error }] : []}>
					{#snippet children(control)}
						<input {...control} class={inputVariants()} type="file" accept={format === "csv" ? ".csv,text/csv" : ".json,application/json"} bind:files disabled={busy} />
					{/snippet}
				</FormField>
			{:else}
				<FormField id={`${id}-data`} label="Vault data" issues={error ? [{ message: error }] : []}>
					{#snippet children(control)}
						<textarea {...control} class={inputVariants()} rows="5" autocomplete="off" spellcheck="false" bind:value={pasted} disabled={busy}></textarea>
					{/snippet}
				</FormField>
			{/if}
			<p class="text-sm">Import adds copies. If you import the same data twice, you get duplicates. The app reads the data on this device.</p>
		{:else}
			<p class="text-sm">Anyone with this file can read your secrets. The export excludes Trash, vault settings, and sharing. Use an encrypted backup for recovery.</p>
			{#if format === "csv"}<p class="text-sm">CSV does not include item timestamps or IDs. Use JSON for password history, URI match settings, and typed custom fields.</p>{/if}
			<FormField id={`${id}-password`} label="Vault master password" required>
				{#snippet children(control)}
					<input {...control} class={inputVariants()} name="master-password" type="password" autocomplete="current-password" bind:value={password} disabled={busy} />
				{/snippet}
			</FormField>
			{#if error}<p role="alert" class="text-sm text-destructive">{error}</p>{/if}
		{/if}

		<div><Button type="submit" disabled={busy}>{mode === "import" ? (busy ? "Importing…" : "Import items") : (busy ? "Preparing export…" : "Download unencrypted export")}</Button></div>
		<p role="status">{notice}</p>
	</form>
</Card>
