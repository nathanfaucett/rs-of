<script lang="ts">
import { Alert, Button, Card, inputVariants } from "@ofsdk/ui";
import { onDestroy } from "svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import type { VaultHandleLike } from "../types";
import { BITWARDEN_MAX_BYTES, BitwardenFormatError, encodeBitwardenJson, parseBitwardenJson } from "./bitwarden";

let { vault }: { vault: VaultHandleLike } = $props();
const fileId = $props.id();
let files = $state<FileList>();
let allowPlaintext = $state(false);
let busy = $state(false);
let error = $state("");
let notice = $state("");
let active = true;
onDestroy(() => { active = false; });

function isCurrent(target: VaultHandleLike) {
	const current = vaultStateModule.vaultData;
	return active && current?.vault === target && !current.inactivity.check();
}

async function importFile(event: SubmitEvent) {
	event.preventDefault();
	const target = vault;
	const file = files?.[0];
	if (busy || !file || !isCurrent(target)) return;
	error = notice = "";
	if (file.size > BITWARDEN_MAX_BYTES) {
		error = "Bitwarden JSON exceeds the 16 MiB import limit.";
		return;
	}
	busy = true;
	let attemptedWrite = false;
	try {
		const json = await file.text();
		if (!isCurrent(target)) return;
		const { items, folders } = parseBitwardenJson(json);
		if (items.length || folders.length) {
			if (!isCurrent(target)) return;
			attemptedWrite = true;
			await target.mutateItems({ folders, upsert: items });
		}
		if (!isCurrent(target)) return;
		files = undefined;
		notice = items.length || folders.length
			? `Import complete: ${items.length} ${items.length === 1 ? "item" : "items"}, ${folders.length} ${folders.length === 1 ? "folder" : "folders"}.`
			: "The file contains no items or folders.";
	} catch (cause) {
		if (isCurrent(target)) error = cause instanceof BitwardenFormatError ? cause.message
			: attemptedWrite ? "Import could not be confirmed. Check the vault before retrying."
			: "Could not read the Bitwarden file.";
	} finally {
		busy = false;
	}
}

async function download() {
	const target = vault;
	if (busy || !allowPlaintext || !isCurrent(target)) return;
	allowPlaintext = false;
	error = notice = "";
	busy = true;
	try {
		const snapshot = await target.readItems();
		if (!isCurrent(target)) return;
		const json = encodeBitwardenJson(snapshot);
		const url = URL.createObjectURL(new Blob([json], { type: "application/json" }));
		const link = document.createElement("a");
		link.href = url;
		link.download = "bitwarden-export.json";
		document.body.append(link);
		try { link.click(); } finally {
			link.remove();
			setTimeout(() => URL.revokeObjectURL(url), 1000);
		}
		notice = "Download requested. Check that the unencrypted file was saved.";
	} catch (cause) {
		if (isCurrent(target)) error = cause instanceof BitwardenFormatError ? cause.message : "Bitwarden export failed.";
	} finally {
		busy = false;
	}
}
</script>

<Card title="Bitwarden import and export" description="Transfer logins, secure notes, and folders with unencrypted Bitwarden JSON.">
	<div class="grid gap-4">
		{#if error}<Alert tone="danger">{error}</Alert>{/if}
		{#if notice}<p role="status">{notice}</p>{/if}
		<form class="grid gap-2" onsubmit={importFile}>
			<p class="text-sm">Import adds copies to this vault. It does not replace existing items.</p>
			<label for={fileId}>Unencrypted Bitwarden JSON file</label>
			<input id={fileId} class={inputVariants()} type="file" accept=".json,application/json" bind:files required disabled={busy} />
			<div><Button variant="secondary" type="submit" disabled={busy || !files?.length}>Import Bitwarden JSON</Button></div>
		</form>
		<div class="grid gap-2">
			<p class="text-sm">Anyone with the exported file can read your passwords and other secrets. Use an encrypted backup for recovery.</p>
			<label class="flex items-center gap-2"><input type="checkbox" bind:checked={allowPlaintext} disabled={busy} /> I understand the export is not encrypted.</label>
			<div><Button variant="secondary" type="button" disabled={busy || !allowPlaintext} onclick={download}>Download unencrypted Bitwarden JSON</Button></div>
		</div>
	</div>
</Card>
