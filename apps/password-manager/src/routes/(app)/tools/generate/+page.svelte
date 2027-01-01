<script lang="ts">
	import { KeyRound, RefreshCw } from "@lucide/svelte";
	import { Button, Card, Checkbox, FormField, Input, Page, PageHeader } from "@ofsdk/ui";
	import { onDestroy } from "svelte";
	import { errorMessage } from "$lib/shared/messages";
	import { isExtension } from "$lib/shared/runtime";
	import PasswordInput from "$lib/vault/secrets/components/PasswordInput.svelte";
	import {
		type CharacterSet,
		defaultCharacterSets,
		defaultPasswordLength,
		GeneratorLengthKey,
		generatePassword,
		maximumPasswordLength,
		minimumPasswordLength,
		passwordEntropyBits,
	} from "$lib/vault/secrets/generate-password";

	const setLabels: { value: CharacterSet; label: string }[] = [
		{ value: "lowercase", label: "Lowercase letters (a–z)" },
		{ value: "uppercase", label: "Uppercase letters (A–Z)" },
		{ value: "digits", label: "Digits (0–9)" },
		{ value: "symbols", label: "Symbols (!@#$…)" },
	];

	let length = $state(defaultPasswordLength);
	let sets = $state<CharacterSet[]>([...defaultCharacterSets]);
	let password = $state("");
	let failure = $state("");
	let browserFillNotice = $state("");

	async function saveBrowserFillLength() {
		try {
			await chrome.storage.local.set({ [GeneratorLengthKey]: length });
			browserFillNotice = "Browser fill length saved.";
		} catch {
			browserFillNotice = "Could not save the browser fill length.";
		}
	}

	/** Keeps the length inside its range, so a blank field never blocks a draw. */
	function editLength(value: string) {
		const parsed = Number.parseInt(value, 10);
		if (Number.isNaN(parsed)) return;
		browserFillNotice = "";
		length = Math.min(maximumPasswordLength, Math.max(minimumPasswordLength, parsed));
	}

	/** A new password comes from the current choices; an invalid choice reports why. */
	function regenerate() {
		try {
			password = generatePassword(length, sets);
			failure = "";
		} catch (cause) {
			password = "";
			failure = errorMessage(cause, "Could not generate a password.");
		}
	}

	// Reading the choices makes any change draw a new password.
	$effect(() => {
		void length;
		void sets;
		regenerate();
	});

	// The generated value lives in this page only; leaving clears it.
	onDestroy(() => {
		password = "";
	});
</script>

<svelte:head><title>Password generator | Password Manager</title></svelte:head>

<Page width="narrow">
	<div class="grid w-full min-w-0 gap-6">
		<PageHeader
			title="Password generator"
			description="Make a strong password here and use it anywhere. Generation works without an unlocked vault and saves nothing."
		/>

		<Card title="Your password">
			<div class="grid gap-4">
				{#if failure}<p role="alert" class="text-sm text-destructive">{failure}</p>{/if}
				<PasswordInput label="generated password" value={password} />
				<div class="flex flex-wrap items-center gap-3">
					<Button variant="default" size="md" type="button" onclick={regenerate}>
						<RefreshCw class="size-4" aria-hidden="true" />
						Generate again
					</Button>
					<p class="mb-0 text-sm text-muted-foreground">
						About {passwordEntropyBits(password.length, sets)} bits of strength.
					</p>
				</div>
			</div>
		</Card>

		<Card title="Choices" description="More length and more character sets make a stronger password.">
			<div class="grid gap-4">
				<FormField id="length" label="Length" description={`From ${minimumPasswordLength} to ${maximumPasswordLength} characters.`}>
					{#snippet children(control)}
						<Input
							{...control}
							type="number"
							min={minimumPasswordLength}
							max={maximumPasswordLength}
							value={String(length)}
							oninput={(event) => editLength(event.currentTarget.value)}
						/>
					{/snippet}
				</FormField>
				{#if isExtension}
					<Button variant="secondary" size="md" type="button" onclick={saveBrowserFillLength}>Use this length for browser fill</Button>
					<p role="status">{browserFillNotice}</p>
				{/if}
				<fieldset class="grid gap-2">
					<legend class="text-sm font-medium">Character sets</legend>
					{#each setLabels as set (set.value)}
						<label class="flex items-center gap-2 text-sm" for={`set-${set.value}`}>
							<Checkbox
								id={`set-${set.value}`}
								checked={sets.includes(set.value)}
								onCheckedChange={(checked) => {
									sets =
										checked === true
											? [...sets, set.value]
											: sets.filter((value) => value !== set.value);
								}}
							/>
							{set.label}
						</label>
					{/each}
				</fieldset>
				<p class="flex items-center gap-2 text-sm text-muted-foreground">
					<KeyRound class="size-4" aria-hidden="true" />
					Each password contains at least one character of every chosen set.
				</p>
			</div>
		</Card>
	</div>
</Page>
