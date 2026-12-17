<script lang="ts">
    import { onMount } from "svelte";
    import SettingsDialog from "$lib/common/components/SettingsDialog.svelte";
    import { settingsDialog } from "$lib/common/state/settingsDialog.svelte";

    onMount(() => settingsDialog.show());
</script>

<SettingsDialog />
