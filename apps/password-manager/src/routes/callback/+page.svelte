<script lang="ts">
import { SigninCallback } from "@ofsdk/ui";
import { onMount } from "svelte";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { application } from "$lib/auth/application.svelte";
import { errorMessage } from "$lib/shared/messages";

let error = $state("");
let complete = $state("");

async function retry() {
  await application.signin();
  return application.error;
}

async function completeSignin() {
  try {
    await application.handleSigninCallback(new URL(location.href));
    complete = "Sign in successful. Redirecting…";
    await goto(resolve("/"), { replaceState: true });
  } catch (cause) {
    error = errorMessage(cause, "Could not sign in. Try again.");
  }
}

onMount(() => { void completeSignin(); });
</script>

<svelte:head><title>Completing sign in | Password Manager</title></svelte:head>

<SigninCallback {error} {complete} {retry} local={{ href: resolve("/"), label: "Continue with local vaults" }} />
