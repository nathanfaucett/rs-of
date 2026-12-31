<script lang="ts">
import { buttonVariants, PageHeader } from "@ofsdk/ui";
import { afterNavigate } from "$app/navigation";
import { resolve } from "$app/paths";
import { page } from "$app/state";

interface Props {
    missing?: boolean;
    /** Renders the page again after the User opens another address. */
    reset?: () => void;
}

let { missing = false, reset }: Props = $props();

const title = $derived(missing ? "Page not found" : "This page could not open");
const failedAddress = page.url.href;

afterNavigate(() => {
    if (page.url.href !== failedAddress) reset?.();
});
</script>

<svelte:head><title>{title} | Password Manager</title></svelte:head>

<PageHeader
    {title}
    description={missing ? "Password Manager has no page at this address." : "Your saved items did not change. Open your vault or Settings to continue."}
/>
<div class="flex flex-wrap gap-2">
    <a class={buttonVariants({ variant: "default", size: "md" })} href={resolve("/vault")}>Open vault</a>
    <a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/settings")}>Open Settings</a>
</div>
