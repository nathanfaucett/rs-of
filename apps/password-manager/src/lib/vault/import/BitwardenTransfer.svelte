<script lang="ts">
import { Alert, Button, Card, FormField, inputVariants, Select } from "@ofsdk/ui";
import { onDestroy, onMount } from "svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import type { Folder, VaultHandleLike } from "../types";
import { BITWARDEN_MAX_BYTES, BitwardenFormatError, encodeBitwardenCsv, encodeBitwardenJson, parseBitwardenCsv, parseBitwardenJson } from "./bitwarden";
import { encodeBitwardenEncryptedJson, parseBitwardenEncryptedJson } from "./bitwarden-encrypted";

let { vault, mode }: { vault: VaultHandleLike; mode: "import" | "export" } = $props();
const id = $props.id();
let format = $derived<"json" | "csv" | "encrypted">(mode === "export" ? "encrypted" : "json");
let source = $state<"file" | "paste">("file");
let files = $state<FileList>();
let pasted = $state("");
let folderId = $state("");
let folders = $state.raw<Folder[]>([]);
let folderError = $state(false);
let password = $state("");
let exportPassword = $state("");
let confirmExportPassword = $state("");

function clearPasswords() {
	password = exportPassword = confirmExportPassword = "";
}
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
	const filePassword = exportPassword;
	clearPasswords();
	let attemptedWrite = false;
	try {
		const text = file ? await file.text() : pasted;
		if (!isCurrent(target)) return;
		const snapshot = format === "encrypted" ? await parseBitwardenEncryptedJson(text, filePassword)
			: format === "csv" ? parseBitwardenCsv(text) : parseBitwardenJson(text);
		if (!isCurrent(target)) return;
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
	if (format === "encrypted" && exportPassword !== confirmExportPassword) {
		error = "The export passwords do not match.";
		return;
	}
	const masterPassword = password;
	const filePassword = exportPassword;
	clearPasswords();
	busy = true;
	let confirmed = false;
	try {
		await target.confirmMasterPassword(masterPassword);
		if (!isCurrent(target)) return;
		confirmed = true;
		const snapshot = await target.readItems();
		if (!isCurrent(target)) return;
		const encrypted = format === "encrypted";
		const contents = encrypted ? await encodeBitwardenEncryptedJson(snapshot, filePassword)
			: format === "csv" ? encodeBitwardenCsv(snapshot) : encodeBitwardenJson(snapshot);
		if (!isCurrent(target)) return;
		const url = URL.createObjectURL(new Blob([contents], { type: format === "csv" ? "text/csv" : "application/json" }));
		const link = document.createElement("a");
		link.href = url;
		link.download = encrypted ? "bitwarden-export-encrypted.json" : `bitwarden-export.${format}`;
		document.body.append(link);
		try { link.click(); } finally {
			link.remove();
			setTimeout(() => URL.revokeObjectURL(url), 1000);
		}
		notice = "Download requested. Check that the file was saved.";
	} catch (cause) {
		if (isCurrent(target)) error = !confirmed ? "Could not confirm your vault master password. Check the password and try again."
			: cause instanceof BitwardenFormatError ? cause.message : "Export failed. Try again.";
	} finally {
		clearPasswords();
		busy = false;
	}
}
</script>

<Card title={mode === "import" ? "Import items" : "Export vault"} description="Transfer personal vault data with Bitwarden files. JSON supports logins, notes, cards, identities, and SSH keys. CSV supports only logins and notes.">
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
				<Select {...control} bind:value={format} disabled={busy} onchange={() => { clearPasswords(); error = notice = ""; }}>
					<option value="json">Bitwarden (JSON)</option>
					<option value="encrypted">Bitwarden (password-protected JSON)</option>
					<option value="csv">Bitwarden (CSV)</option>
				</Select>
			{/snippet}
		</FormField>
		{#if mode === "import"}
			<FormField id={`${id}-source`} label="Import from">
				{#snippet children(control)}
					<Select {...control} bind:value={source} disabled={busy} onchange={() => { clearPasswords(); pasted = ""; files = undefined; error = notice = ""; }}>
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
			{#if format !== "encrypted"}
				<Alert tone="warning" title="This file is not encrypted">Anyone who opens this file can read your passwords and other secrets. To protect them, select the password-protected format.</Alert>
			{/if}
			<p class="text-sm">The export excludes Trash, attachments, vault settings, and sharing. Restore any items you need from Trash before you export.</p>
			{#if format === "csv"}<p class="text-sm">CSV does not include item timestamps or IDs. Use JSON for password history, URI match settings, and typed custom fields.</p>
			{:else}<p class="text-sm">This file keeps all password history. Bitwarden imports only the first five entries per item.</p>{/if}
			<FormField id={`${id}-password`} label="Vault master password" required>
				{#snippet children(control)}
					<input {...control} class={inputVariants()} name="master-password" type="password" autocomplete="current-password" bind:value={password} disabled={busy} />
				{/snippet}
			</FormField>
		{/if}
		{#if format === "encrypted"}
			<FormField id={`${id}-export-password`} label="Export password" required description={mode === "export" ? "Use a strong, unique password. You need it to import the file." : "Enter the password used to protect this file."}>
				{#snippet children(control)}
					<input {...control} class={inputVariants()} type="password" autocomplete={mode === "export" ? "new-password" : "off"} bind:value={exportPassword} disabled={busy} />
				{/snippet}
			</FormField>
			{#if mode === "export"}
				<FormField id={`${id}-confirm-export-password`} label="Confirm export password" required>
					{#snippet children(control)}
						<input {...control} class={inputVariants()} type="password" autocomplete="new-password" bind:value={confirmExportPassword} disabled={busy} />
					{/snippet}
				</FormField>
			{/if}
		{/if}
		{#if mode === "export" && error}<p role="alert" class="text-sm text-destructive">{error}</p>{/if}

		<div><Button type="submit" disabled={busy}>{mode === "import" ? (busy ? "Importing…" : "Import items") : (busy ? "Preparing export…" : format === "encrypted" ? "Download encrypted export" : "Download unencrypted export")}</Button></div>
		<p role="status">{notice}</p>
	</form>
</Card>
