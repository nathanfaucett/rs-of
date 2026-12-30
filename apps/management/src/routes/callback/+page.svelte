<script lang="ts">
    import { SigninCallback } from "@ofsdk/ui";
    import { onMount } from "svelte";
    import { goto } from "$app/navigation";
    import { resolve } from "$app/paths";
    import { page } from "$app/state";
    import { createdClients } from "$lib/common/state/createdClients.svelte";
    import { getOidcClient } from "$lib/common/state/oidc.svelte";

    let callbackError = $state("");
    let callbackErrorDescription = $state("");
    let callbackComplete = $state(false);
    let popupCallback = $state(false);

    onMount(async () => {
        const searchParams = new URLSearchParams(page.url.searchParams);
        const hashParams = new URLSearchParams(page.url.hash.replace(/^#/, ""));

        const error = searchParams.get("error") ?? hashParams.get("error");
        const errorDescription =
            searchParams.get("error_description") ??
            hashParams.get("error_description") ??
            "";

        if (error) {
            callbackError = error;
            callbackErrorDescription = errorDescription;
            return;
        }

        try {
            await getOidcClient().handleSigninCallback();
            createdClients.clear();
            popupCallback = window.opener != null && window.opener !== window;
            if (popupCallback) {
                callbackComplete = true;
                return;
            }
            await goto(resolve("/"));
        } catch (err) {
            callbackError = "callback_error";
            callbackErrorDescription =
                err instanceof Error ? err.message : String(err);
        }
    });
</script>

<SigninCallback
    error={[callbackError, callbackErrorDescription].filter(Boolean).join(": ")}
    complete={callbackComplete && popupCallback ? "Sign in complete. You can close this window and return to the app." : ""}
    retryHref={resolve("/signin")}
/>
