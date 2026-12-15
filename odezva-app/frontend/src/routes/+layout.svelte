<script lang="ts">
    import '@fontsource-variable/inter';
    import '../app.css';
    import { startConnection } from '$lib/state/connection.svelte';
    import '$lib/state/projects.svelte';
    import '$lib/state/jobs.svelte';
    import '$lib/state/theme.svelte';
    import TopBar from '$lib/components/TopBar.svelte';
    import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
    import { pendingDialog } from '$lib/state/dialog.svelte';
    import '$lib/state/saved.svelte';
    import '$lib/state/project.svelte';

    let { children } = $props();

    startConnection();
</script>

<svelte:head>
    <title>Odezva</title>
</svelte:head>

<div class="flex h-full flex-col">
    <TopBar />
    <main class="flex min-h-0 flex-1 flex-col">
        {@render children()}
    </main>
</div>

{#if pendingDialog()}
    {@const request = pendingDialog()!}
    <ConfirmDialog {...request} />
{/if}
