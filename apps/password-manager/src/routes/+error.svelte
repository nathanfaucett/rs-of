<script lang="ts">
import { page } from "$app/state";
import NavSidebar from "./(app)/layout/NavSidebar.svelte";
import PageError from "./(app)/layout/PageError.svelte";
</script>

<NavSidebar>
    <div class="mx-auto w-full max-w-5xl min-w-0">
        <PageError missing={page.status === 404} />
    </div>
</NavSidebar>
