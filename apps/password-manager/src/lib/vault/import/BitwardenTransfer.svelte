<script lang="ts">
import { Alert, Button, Card, FormField, focusFirstInvalid, inputVariants, Select } from "@ofsdk/ui";
import { onDestroy, onMount } from "svelte";
import { beforeNavigate } from "$app/navigation";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import type { Folder, VaultHandleLike } from "../types";
import { BITWARDEN_MAX_BYTES, BitwardenFormatError, encodeBitwardenCsv, encodeBitwardenJson, parseBitwardenCsv, parseBitwardenJson } from "./bitwarden";
import { BitwardenPasswordError, encodeBitwardenEncryptedJson, parseBitwardenEncryptedJson } from "./bitwarden-encrypted";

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

function issues(place: ErrorPlace) {
	return failure?.place === place ? [{ message: failure.text }] : [];
}

function clearPasswords() {
	password = exportPassword = confirmExportPassword = "";
}
let busy = $state(false);
/** The current import step. The counts are present only while the vault reports them. */
let progress = $state.raw<{ step: string; written?: number; total?: number }>();
let announcement = $state("");
let announcedAt = 0;
const ANNOUNCE_INTERVAL_MS = 5000;
type ErrorPlace = "data" | "masterPassword" | "exportPassword" | "confirmation" | "form";
let failure = $state.raw<{ place: ErrorPlace; text: string }>();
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

function showProgress(step: string, written?: number, total?: number) {
	const counting = written !== undefined && progress?.written !== undefined;
	progress = { step, written, total };
	// A screen reader hears each new step, but only some of the counts.
	if (counting && performance.now() - announcedAt < ANNOUNCE_INTERVAL_MS) return;
	announcement = step;
	announcedAt = performance.now();
}

beforeNavigate((navigation) => {
	// A lock retires the vault first and must not wait for an answer.
	if (!progress || vaultStateModule.vaultData?.vault !== vault) return;
	if (navigation.willUnload) navigation.cancel();
	else if (!window.confirm("The import is not finished. If you leave this page, it continues, but you will not see the result. Leave this page?")) navigation.cancel();
});

/** Shows an error at its field and moves focus there. */
function fail(form: HTMLFormElement, place: ErrorPlace, text: string) {
	failure = { place, text };
	void focusFirstInvalid(form);
}

async function importItems(event: SubmitEvent & { currentTarget: HTMLFormElement }) {
	event.preventDefault();
	const form = event.currentTarget;
	const target = vault;
	const file = source === "file" ? files?.[0] : undefined;
	if (busy || !isCurrent(target)) return;
	failure = undefined;
	notice = "";
	if ((source === "file" && !file) || (source === "paste" && !pasted.trim())) {
		return fail(form, "data", source === "file" ? "Choose a file to import." : "Paste the vault data to import.");
	}
	if ((file?.size ?? new Blob([pasted]).size) > BITWARDEN_MAX_BYTES) {
		return fail(form, "data", "This import exceeds the 16 MiB limit.");
	}
	busy = true;
	const filePassword = exportPassword;
	clearPasswords();
	let attemptedWrite = false;
	showProgress("Reading the data…");
	try {
		const text = file ? await file.text() : pasted;
		if (!isCurrent(target)) return;
		const snapshot = format === "encrypted" ? await parseBitwardenEncryptedJson(text, filePassword)
			: format === "csv" ? parseBitwardenCsv(text) : parseBitwardenJson(text);
		if (!isCurrent(target)) return;
		if (snapshot.items.length || snapshot.folders.length) {
			const items = folderId ? snapshot.items.map((item) => item.folderId ? item : { ...item, folderId }) : snapshot.items;
			const records = snapshot.folders.length ? "items and folders" : "items";
			attemptedWrite = true;
			showProgress(`Encrypting ${records}…`);
			await target.mutateItems({ folders: snapshot.folders, upsert: items }, (written, total) => {
				if (written === total) showProgress("Finishing the import…");
				else showProgress(`Saving ${written.toLocaleString()} of ${total.toLocaleString()} ${records}…`, written, total);
			});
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
		if (!isCurrent(target)) return;
		busy = false;
		fail(form, cause instanceof BitwardenPasswordError ? "exportPassword" : "data",
			cause instanceof BitwardenFormatError ? cause.message
				: attemptedWrite ? "Import could not be confirmed. Check the vault before you try again."
				: "Could not read the vault data. Check the selected format and try again.");
	} finally {
		progress = undefined;
		announcement = "";
		busy = false;
	}
}

async function exportItems(event: SubmitEvent & { currentTarget: HTMLFormElement }) {
	event.preventDefault();
	const form = event.currentTarget;
	const target = vault;
	if (busy || !password || !isCurrent(target)) return;
	failure = undefined;
	notice = "";
	if (format === "encrypted" && exportPassword !== confirmExportPassword) {
		return fail(form, "confirmation", "The export passwords do not match.");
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
		if (!isCurrent(target)) return;
		if (!confirmed) fail(form, "masterPassword", "Could not confirm your vault master password. Check the password and try again.");
		else fail(form, "form", cause instanceof BitwardenFormatError ? cause.message : "Export failed. Try again.");
	} finally {
		clearPasswords();
		busy = false;
	}
}
</script>

<Card>
	<form class="grid gap-4" onsubmit={mode === "import" ? importItems : exportItems} oninput={() => { failure = undefined; }} aria-busy={busy}>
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
				<Select {...control} bind:value={format} disabled={busy} onchange={() => { clearPasswords(); notice = ""; }}>
					<option value="json">Bitwarden (JSON)</option>
					<option value="encrypted">Bitwarden (password-protected JSON)</option>
					<option value="csv">Bitwarden (CSV)</option>
				</Select>
			{/snippet}
		</FormField>
		{#if mode === "import"}
			<FormField id={`${id}-source`} label="Import from">
				{#snippet children(control)}
					<Select {...control} bind:value={source} disabled={busy} onchange={() => { clearPasswords(); pasted = ""; files = undefined; notice = ""; }}>
						<option value="file">File</option>
						<option value="paste">Pasted data</option>
					</Select>
				{/snippet}
			</FormField>
			{#if source === "file"}
				<FormField id={`${id}-data`} label="Bitwarden file" description="Maximum file size: 16 MiB." issues={issues("data")}>
					{#snippet children(control)}
						<input {...control} class={inputVariants()} type="file" accept={format === "csv" ? ".csv,text/csv" : ".json,application/json"} bind:files disabled={busy} />
					{/snippet}
				</FormField>
			{:else}
				<FormField id={`${id}-data`} label="Vault data" issues={issues("data")}>
					{#snippet children(control)}
						<textarea {...control} class={inputVariants()} rows="5" autocomplete="off" spellcheck="false" bind:value={pasted} readonly={busy}></textarea>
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
			<FormField id={`${id}-password`} label="Vault master password" required issues={issues("masterPassword")}>
				{#snippet children(control)}
					<input {...control} class={inputVariants()} name="master-password" type="password" autocomplete="current-password" bind:value={password} readonly={busy} />
				{/snippet}
			</FormField>
		{/if}
		{#if format === "encrypted"}
			<FormField id={`${id}-export-password`} label="Export password" required issues={issues("exportPassword")} description={mode === "export" ? "Use a strong, unique password. You need it to import the file." : "Enter the password used to protect this file."}>
				{#snippet children(control)}
					<input {...control} class={inputVariants()} type="password" autocomplete={mode === "export" ? "new-password" : "off"} bind:value={exportPassword} readonly={busy} />
				{/snippet}
			</FormField>
			{#if mode === "export"}
				<FormField id={`${id}-confirm-export-password`} label="Confirm export password" required issues={issues("confirmation")}>
					{#snippet children(control)}
						<input {...control} class={inputVariants()} type="password" autocomplete="new-password" bind:value={confirmExportPassword} readonly={busy} />
					{/snippet}
				</FormField>
			{/if}
		{/if}
		{#if failure?.place === "form"}<p role="alert" class="text-sm text-destructive">{failure.text}</p>{/if}

		<!-- A disabled button loses keyboard focus, so this one stays enabled while it works. -->
		<div><Button type="submit" aria-busy={busy}>{mode === "import" ? (busy ? "Importing…" : "Import items") : (busy ? "Preparing export…" : format === "encrypted" ? "Download encrypted export" : "Download unencrypted export")}</Button></div>
		{#if progress}
			<div class="grid gap-1 text-sm">
				<p id={`${id}-progress`}>{progress.step}</p>
				<progress class="h-2 w-full accent-primary" aria-labelledby={`${id}-progress`} value={progress.written} max={progress.total}></progress>
			</div>
		{/if}
		<p role="status" class={progress ? "sr-only" : ""}>{progress ? announcement : notice}</p>
	</form>
</Card>
