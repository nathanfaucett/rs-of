<script lang="ts">
	import { Pencil, Search, Vault, Lock, Globe } from "@lucide/svelte";
	// @ts-ignore - used in template
	import { Alert, Button, Card, Input, buttonVariants } from "@ofsdk/ui";
	// @ts-ignore - used in template
	import { onMount, onDestroy } from "svelte";
	import { vaultStateModule } from "$lib/shared/state/vault.svelte";
	import { searchItems, type ItemSort, type ItemTypeFilter } from "$lib/vault/secrets/search";
	import { createLocalSecretWorkflow } from "$lib/vault/secrets/workflow.svelte";
	import type { Secret } from "$lib/vault/secrets/secret";
	import type { VaultIdentity } from "$lib/vault/vault";

	let vault = $derived(vaultStateModule.vaultData?.vault);
	let vaultStatus = $derived(vaultStateModule.state.status);

	const vaultState = vaultStateModule.state;

	let workflow = $state<ReturnType<typeof createLocalSecretWorkflow> | null>(null);
	let searchText = $state("");
	let itemType = $state<ItemTypeFilter>("all");
	let favoritesOnly = $state(false);
	let sort = $state<ItemSort>("favorites");
	let showPassword = $state(false);
	let copiedId = $state<string | null>(null);
	let fillNotice = $state("");

	const results = $derived(
		workflow
			? searchItems(workflow.records, { text: searchText, kind: itemType, favoritesOnly, sort })
			: [],
	);

	function initWorkflow() {
		if (vault && !workflow) {
			workflow = createLocalSecretWorkflow({ vault });
		} else if (!vault && workflow) {
			workflow.dispose();
			workflow = null;
		}
	}

	$effect(() => {
		initWorkflow();
		return () => {
			workflow?.dispose();
			workflow = null;
		};
	});

	function handleKeydown(e: KeyboardEvent) {
		if (e.key === "Escape" && (vaultStatus === "create-vault" || vaultStatus === "unlock-vault" || vaultStatus === "restore-vault")) {
			vaultStateModule.showVaultSelector();
		}
	}

	async function quickFill(itemId: string) {
		if (!vault?.quickFill) return;
		fillNotice = "";
		try {
			await vault.quickFill(itemId);
			fillNotice = "Login filled.";
		} catch {
			fillNotice = "Login not filled.";
		}
	}

	async function copyToClipboard(text: string, id: string) {
		await navigator.clipboard.writeText(text);
		copiedId = id;
		setTimeout(() => (copiedId = null), 2000);
	}

	function clearFilters() {
		searchText = "";
		itemType = "all";
		favoritesOnly = false;
		sort = "favorites";
		workflow?.setFolderFilter("all");
	}

	function openDetail(itemId: string) {
		if (workflow) workflow.open(itemId);
	}

	function closeDetail() {
		if (workflow) workflow.open(null);
	}

	async function lockVault() {
		await vaultStateModule.lockVault();
	}

	function showCreateVault() {
		vaultStateModule.state = { status: "create-vault" };
	}

	function selectVault(identity: VaultIdentity) {
		vaultStateModule.state = { status: "unlock-vault", identity };
	}
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="w-[360px] min-h-0 flex flex-col bg-background">
	{#if vaultStatus === "loading"}
		<div class="flex h-32 items-center justify-center">
			<p role="status">Loading…</p>
		</div>
	{:else if vaultStatus === "select-vault"}
		<div class="flex flex-col gap-4 p-4">
			<div class="flex items-center gap-2.5">
				<Vault class="size-5 text-primary" aria-hidden="true" />
				<span class="font-semibold">Password Manager</span>
			</div>
			{#if vaultState.status === "select-vault" && vaultState.vaults.length > 0}
				<Card title="Your vaults" description="Select a vault to unlock.">
					<div class="grid gap-2">
						{#each vaultState.vaults as identity (identity.id)}
							<Button
								variant="secondary"
								class="h-auto min-h-10 justify-start whitespace-normal break-all text-left"
								type="button"
								onclick={() => selectVault(identity)}
							>
								{identity.label}
							</Button>
						{/each}
					</div>
				</Card>
			{:else}
				<Card title="No vaults yet" description="Create a vault to get started.">
					<Button variant="primary" class="w-full" onclick={showCreateVault}>Create vault</Button>
				</Card>
			{/if}
			<Card title="Sync &amp; backup" description="Set up sync in Settings to access your vault on other devices.">
				<a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/settings")} target="_blank" rel="noopener">Open settings</a>
			</Card>
		</div>
	{:else if vaultStatus === "create-vault" || vaultStatus === "unlock-vault" || vaultStatus === "restore-vault" || vaultStatus === "error"}
			<div class="flex-1 overflow-auto p-4">
				{#if vaultStatus === "create-vault"}
					{@render CreateVaultForm()}
				{:else if vaultStatus === "unlock-vault"}
					{@render UnlockVaultForm({ identity: (vaultState as { status: "unlock-vault"; identity: VaultIdentity }).identity })}
				{:else if vaultStatus === "restore-vault"}
					{@render RestoreVaultForm()}
				{:else if vaultStatus === "error"}
					<Alert tone="danger" title="Error">{ (vaultState as { status: "error"; message: string }).message }</Alert>
					<Button variant="secondary" class="mt-4 w-full" onclick={vaultStateModule.showVaultSelector}>Try again</Button>
			{/if}
			</div>
		{:else if vaultStatus === "unlocked"}
		<div class="flex-1 min-h-0 flex flex-col overflow-hidden">
			{#if !workflow}
				<div class="flex h-32 items-center justify-center">
					<p role="status">Loading…</p>
				</div>
			{:else}
			<div class="shrink-0 border-b border-border p-3">
				<div class="flex items-center gap-2">
					<Input
						type="search"
						placeholder="Search items…"
						value={searchText}
						oninput={(e) => (searchText = e.currentTarget.value)}
						class="flex-1"
						aria-label="Search items"
					/>
					<Button variant="ghost" size="icon" aria-label="Lock vault" onclick={lockVault}>
						<Lock class="size-4" aria-hidden="true" />
					</Button>
				</div>
				{#if fillNotice}
					<p class="mt-2 text-xs text-muted-foreground" role="status">{fillNotice}</p>
				{/if}
			</div>

			<div class="flex-1 min-h-0 overflow-y-auto p-3">
				{#if workflow.loading}
					<p role="status" class="text-center py-8 text-muted-foreground">Loading items…</p>
				{:else if workflow.loadError}
					<Alert tone="danger" title="Vault unavailable">{workflow.loadError}</Alert>
				{:else if results.length === 0}
					<div class="flex flex-col items-center justify-center h-full text-center text-muted-foreground">
						{#if !workflow.hasItems}
							<Vault class="size-12 mb-2 opacity-50" aria-hidden="true" />
							<p class="text-sm">No items yet</p>
							<a class={buttonVariants({ variant: "secondary", size: "sm" })} href={resolve("/vault/new?kind=login")} target="_blank" rel="noopener">Add login</a>
						{:else}
							<Search class="size-12 mb-2 opacity-50" aria-hidden="true" />
							<p class="text-sm">No items match</p>
							<Button variant="ghost" size="sm" class="mt-2" onclick={clearFilters}>Clear filters</Button>
						{/if}
					</div>
				{:else}
					<ul class="flex flex-col gap-1" role="list" aria-label="Vault items">
						{#each results as item (item.id)}
							{@render ItemRow({ item, workflow, quickFill, copyToClipboard, copiedId, openDetail })}
						{/each}
					</ul>
				{/if}
			</div>

			{#if workflow.detail}
				{@render DetailPanel({ workflow, onClose: closeDetail })}
			{/if}
			{/if}
		</div>
	{/if}
</div>

<script lang="ts" module>
	import { Trash2, Copy, Eye, EyeOff, Check, Key, X } from "@lucide/svelte";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";

	let vaultName = $state("");
	let password = $state("");
	let confirmPassword = $state("");
	let backup = $state("");
	let error = $state("");
	let busy = $state(false);
	// @ts-ignore - used in snippets
	let showPassword = $state(false);

	async function createVault() {
		if (busy || !vaultName.trim() || !password) return;
		if (password !== confirmPassword) { error = "Passwords do not match."; return; }
		if (password.length < 8) { error = "Password must be at least 8 characters."; return; }
		busy = true;
		error = "";
		try {
			await vaultStateModule.createVault(password, vaultName.trim());
			password = "";
			confirmPassword = "";
			vaultName = "";
		} catch (cause) {
			error = cause instanceof Error ? cause.message : "Failed to create vault.";
		} finally {
			busy = false;
		}
	}

	async function unlockVault() {
		if (busy || !password) return;
		busy = true;
		error = "";
		try {
			await vaultStateModule.unlockExistingVault(password, (vaultStateModule.state as { status: "unlock-vault"; identity: VaultIdentity }).identity);
			password = "";
		} catch (cause) {
			error = cause instanceof Error ? cause.message : "Failed to unlock vault.";
		} finally {
			busy = false;
		}
	}

	async function restoreVault() {
		if (busy || !backup.trim() || !password) return;
		busy = true;
		error = "";
		try {
			await vaultStateModule.prepareRestore(password, backup.trim());
			await vaultStateModule.confirmRestore();
			backup = "";
			password = "";
		} catch (cause) {
			error = cause instanceof Error ? cause.message : "Failed to restore vault.";
		} finally {
			busy = false;
		}
	}
</script>

{#snippet ItemRow({ item, workflow, quickFill, copyToClipboard, copiedId, openDetail }: { item: Secret; workflow: ReturnType<typeof import("$lib/vault/secrets/workflow.svelte").createLocalSecretWorkflow>; quickFill: (itemId: string) => Promise<void>; copyToClipboard: (text: string, id: string) => Promise<void>; copiedId: string | null; openDetail: (itemId: string) => void })}
	<li class="group relative flex items-start gap-2 rounded-lg border bg-card p-2.5 shadow-sm transition-colors hover:border-primary/40 hover:bg-primary/5">
		<Button
			variant="ghost"
			size="sm"
			class="h-auto min-h-9 flex-1 justify-start whitespace-normal px-2 py-1.5 text-left font-medium text-sm"
			type="button"
			disabled={!workflow.canEdit}
			onclick={() => openDetail(item.id)}
		>
			<div class="flex items-center gap-2 min-w-0">
				{#if item.favorite}
					<span class="text-amber-500 shrink-0" aria-hidden="true">★</span>
				{/if}
				<span class="min-w-0 truncate">{item.name}</span>
			</div>
		</Button>
		{#if item.kind === "login" && item.username}
			<div class="flex shrink-0 items-center gap-1 text-xs text-muted-foreground">
				<span class="truncate max-w-[120px]">{item.username}</span>
			</div>
		{/if}
		<div class="flex shrink-0 items-center gap-0.5">
			{#if item.kind === "login"}
				<Button
					variant="ghost"
					size="icon"
					class="text-muted-foreground hover:text-foreground hover:bg-accent rounded"
					type="button"
					aria-label={`Copy username: ${item.name}`}
					onclick={() => copyToClipboard(item.username ?? "", item.id)}
				>
					<Copy class="size-3.5" aria-hidden="true" />
					{#if copiedId === item.id}
						<Check class="size-3.5 text-primary" aria-hidden="true" />
					{/if}
				</Button>
				<Button
					variant="ghost"
					size="icon"
					class="text-muted-foreground hover:text-foreground hover:bg-accent rounded"
					type="button"
					aria-label={`Copy password: ${item.name}`}
					onclick={() => copyToClipboard(item.secret ?? "", item.id)}
				>
					<Key class="size-3.5" aria-hidden="true" />
					{#if copiedId === item.id}
						<Check class="size-3.5 text-primary" aria-hidden="true" />
					{/if}
				</Button>
				<Button
					variant="secondary"
					size="icon"
					class="text-primary hover:bg-primary/10"
					type="button"
					aria-label={`Fill: ${item.name}`}
					onclick={() => quickFill(item.id)}
				>
					<Globe class="size-3.5" aria-hidden="true" />
				</Button>
			{/if}
			<Button
				variant="ghost"
				size="icon"
				class="text-muted-foreground hover:text-foreground hover:bg-accent rounded"
				type="button"
				aria-label={`Edit: ${item.name}`}
				onclick={() => goto(resolve(`/vault/edit/${item.id}`))}
			>
				<Pencil class="size-3.5" aria-hidden="true" />
			</Button>
			<Button
				variant="ghost"
				size="icon"
				class="text-muted-foreground hover:text-destructive hover:bg-destructive/10 rounded"
				type="button"
				aria-label={`Delete: ${item.name}`}
				onclick={(event) => {
					event.stopPropagation();
					workflow.open(null);
					workflow.delete(item);
				}}
			>
				<Trash2 class="size-3.5" aria-hidden="true" />
			</Button>
		</div>
	</li>
{/snippet}

{#snippet DetailPanel({ workflow, onClose }: { workflow: ReturnType<typeof import("$lib/vault/secrets/workflow.svelte").createLocalSecretWorkflow>; onClose: () => void })}
	<div class="fixed inset-0 z-50 bg-background border-l border-border lg:relative lg:inset-auto lg:w-80 lg:border lg:rounded-lg lg:shadow-lg">
		<div class="flex h-full flex-col">
			<div class="shrink-0 border-b border-border p-3 flex items-center justify-between">
				<h3 class="font-medium truncate">{workflow.detail?.name}</h3>
				<Button variant="ghost" size="icon" onclick={onClose} aria-label="Close">
					<X class="size-4" aria-hidden="true" />
				</Button>
			</div>
			<div class="flex-1 overflow-y-auto p-3 space-y-3">
				{#if workflow.detail?.kind === "login"}
					{@render DetailField({ label: "Username", value: (workflow.detail as any).username ?? "", copyAction: () => copyToClipboard((workflow.detail as any).username ?? "", workflow.detail?.id ?? ""), copied: copiedId === workflow.detail?.id })}
					{@render DetailField({ label: "Password", value: (workflow.detail as any).secret ?? "", copyAction: () => copyToClipboard((workflow.detail as any).secret ?? "", workflow.detail?.id ?? ""), copied: copiedId === workflow.detail?.id, isPassword: true })}
					{#each workflow.detail?.uris ?? [] as uri (uri.uri)}
						{@render DetailField({ label: "URI", value: uri.uri, copyAction: () => copyToClipboard(uri.uri, workflow.detail?.id ?? ""), copied: copiedId === workflow.detail?.id })}
					{/each}
				{:else if workflow.detail?.kind === "secureNote"}
					{@render DetailField({ label: "Note", value: (workflow.detail as any).notes ?? "", copyAction: () => copyToClipboard((workflow.detail as any).notes ?? "", workflow.detail?.id ?? ""), copied: copiedId === workflow.detail?.id, multiline: true })}
				{/if}
				{#if (workflow.detail as any).fields?.length}
					<div class="pt-2 border-t border-border">
						<h4 class="text-xs font-medium text-muted-foreground mb-2">Custom fields</h4>
						{#each (workflow.detail as any).fields as field (field.name)}
							{@render DetailField({ label: field.name, value: field.value, copyAction: () => copyToClipboard(field.value, workflow.detail?.id ?? ""), copied: copiedId === workflow.detail?.id, isPassword: field.type === "password" })}
						{/each}
					</div>
				{/if}
			</div>
			<div class="shrink-0 border-t border-border p-3 flex gap-2">
				<Button variant="secondary" size="sm" class="flex-1" onclick={() => goto(resolve(`/vault/edit/${workflow.detail?.id}`))}>Edit</Button>
				<Button variant="secondary" size="sm" class="flex-1" onclick={onClose}>Done</Button>
			</div>
		</div>
	</div>
{/snippet}

{#snippet DetailField({ label, value, copyAction, copied, isPassword = false, multiline = false }: { label: string; value: string; copyAction: () => Promise<void>; copied: boolean; isPassword?: boolean; multiline?: boolean })}
	<div class="flex flex-col gap-1">
		<label class="text-xs font-medium text-muted-foreground" for={multiline ? "detail-note" : "detail-value"}>{label}</label>
		<div class="flex items-center gap-1">
			{#if multiline}
				<textarea
					id="detail-note"
					value={value}
					readonly
					class="flex-1 min-w-0 bg-transparent border-none focus-visible:outline-none text-sm h-20 resize-y"
				></textarea>
			{:else}
				<input
					id="detail-value"
					type={isPassword && !showPassword ? "password" : "text"}
					value={value}
					readonly
					class="flex-1 min-w-0 bg-transparent border-none focus-visible:outline-none text-sm"
				/>
			{/if}
			<Button
				variant="ghost"
				size="icon"
				class="shrink-0 text-muted-foreground hover:text-foreground hover:bg-accent rounded"
				type="button"
				aria-label={copied ? "Copied" : `Copy ${label.toLowerCase()}`}
				onclick={copyAction}
			>
				{#if copied}
					<Check class="size-3.5 text-primary" aria-hidden="true" />
				{:else if isPassword && showPassword}
					<EyeOff class="size-3.5" aria-hidden="true" />
				{:else if isPassword}
					<Eye class="size-3.5" aria-hidden="true" />
				{:else}
					<Copy class="size-3.5" aria-hidden="true" />
				{/if}
			</Button>
			{#if isPassword}
				<Button
					variant="ghost"
					size="icon"
					class="shrink-0 text-muted-foreground hover:text-foreground hover:bg-accent rounded"
					type="button"
					aria-label={showPassword ? "Hide password" : "Show password"}
					onclick={() => (showPassword = !showPassword)}
				>
					{#if showPassword}<EyeOff class="size-3.5" />{:else}<Eye class="size-3.5" />{/if}
				</Button>
			{/if}
		</div>
	</div>
{/snippet}

{#snippet CreateVaultForm()}
	<div class="space-y-4">
		<h3 class="font-medium">Create vault</h3>
		<p class="text-sm text-muted-foreground">Your passwords are stored locally, encrypted with your master password.</p>
		<form class="space-y-3" onsubmit={(e) => { e.preventDefault(); createVault(); }}>
			<div>
				<label for="popup-vault-name" class="block text-sm font-medium mb-1">Vault name</label>
				<Input id="popup-vault-name" bind:value={vaultName} placeholder="Personal" class="w-full" />
			</div>
			<div>
				<label for="popup-master-password" class="block text-sm font-medium mb-1">Master password</label>
				<div class="flex gap-1">
					<Input id="popup-master-password" type={showPassword ? "text" : "password"} bind:value={password} autocomplete="new-password" class="flex-1" />
					<Button variant="ghost" size="icon" type="button" onclick={() => (showPassword = !showPassword)} aria-label={showPassword ? "Hide" : "Show"}>
						{#if showPassword}<EyeOff class="size-4" />{:else}<Eye class="size-4" />{/if}
					</Button>
				</div>
			</div>
			<div>
				<label for="popup-confirm-password" class="block text-sm font-medium mb-1">Confirm password</label>
				<Input id="popup-confirm-password" type={showPassword ? "text" : "password"} bind:value={confirmPassword} autocomplete="new-password" class="w-full" />
			</div>
			{#if error}
				<div class="text-sm"><Alert tone="danger">{error}</Alert></div>
			{/if}
			<div class="flex gap-2">
				<Button variant="secondary" size="sm" type="button" onclick={vaultStateModule.showVaultSelector}>Cancel</Button>
				<Button variant="primary" size="sm" type="submit" class="flex-1" disabled={busy}>{busy ? "Creating…" : "Create vault"}</Button>
			</div>
		</form>
	</div>
{/snippet}

{#snippet UnlockVaultForm({ identity }: { identity: { id: string; label: string } })}
	<div class="space-y-4">
		<h3 class="font-medium">Unlock: {identity.label}</h3>
		<p class="text-sm text-muted-foreground">Vault ID: {identity.id}</p>
		<form class="space-y-3" onsubmit={(e) => { e.preventDefault(); unlockVault(); }}>
			<div>
				<label for="popup-unlock-password" class="block text-sm font-medium mb-1">Master password</label>
				<div class="flex gap-1">
					<Input id="popup-unlock-password" type={showPassword ? "text" : "password"} bind:value={password} autocomplete="current-password" class="flex-1" {@attach (el) => el.focus()} />
					<Button variant="ghost" size="icon" type="button" onclick={() => (showPassword = !showPassword)} aria-label={showPassword ? "Hide" : "Show"}>
						{#if showPassword}<EyeOff class="size-4" />{:else}<Eye class="size-4" />{/if}
					</Button>
				</div>
			</div>
			{#if error}
				<div class="text-sm"><Alert tone="danger">{error}</Alert></div>
			{/if}
			<div class="flex gap-2">
				<Button variant="secondary" size="sm" type="button" onclick={vaultStateModule.showVaultSelector}>Back</Button>
				<Button variant="primary" size="sm" type="submit" class="flex-1" disabled={busy}>{busy ? "Unlocking…" : "Unlock"}</Button>
			</div>
		</form>
	</div>
{/snippet}

{#snippet RestoreVaultForm()}
	<div class="space-y-4">
		<h3 class="font-medium">Restore vault</h3>
		<p class="text-sm text-muted-foreground">Paste your encrypted backup to restore.</p>
		<div>
			<label for="popup-backup-content" class="block text-sm font-medium mb-1">Backup content</label>
			<textarea id="popup-backup-content" class="w-full min-h-[100px] p-2 border rounded bg-input text-sm font-mono" bind:value={backup} placeholder="Paste backup here…"></textarea>
		</div>
		<div>
			<label for="popup-restore-password" class="block text-sm font-medium mb-1">Master password</label>
			<Input id="popup-restore-password" type={showPassword ? "text" : "password"} bind:value={password} autocomplete="new-password" class="w-full" />
		</div>
		{#if error}
			<div class="text-sm"><Alert tone="danger">{error}</Alert></div>
		{/if}
		<div class="flex gap-2">
			<Button variant="secondary" size="sm" type="button" onclick={vaultStateModule.showVaultSelector}>Cancel</Button>
			<Button variant="primary" size="sm" type="button" class="flex-1" onclick={restoreVault} disabled={busy}>{busy ? "Restoring…" : "Restore"}</Button>
		</div>
	</div>
{/snippet}
