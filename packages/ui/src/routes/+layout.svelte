<script lang="ts">
    import "$lib/theme.css";

    const { children } = $props();
</script>

<div class="overflow-x-hidden overflow-y-auto">
    <div class="container mx-auto p-4">
        {@render children()}
    </div>
</div>
