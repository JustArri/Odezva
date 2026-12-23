<script lang="ts">
    import '@fontsource-variable/inter';
    import '../app.css';
    import { editor } from '$lib/state/connection.svelte';
    import { startJobServices } from '$lib/state/jobServices.svelte';
    import { openProjects } from '$lib/state/projects.svelte';
    import '$lib/state/jobs.svelte';
    import '$lib/state/solvers.svelte';
    import '$lib/state/theme.svelte';
    import TopBar from '$lib/components/TopBar.svelte';
    import LicenseNotice from '$lib/components/LicenseNotice.svelte';
    import '$lib/state/license.svelte';
    import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
    import { pendingDialog } from '$lib/state/dialog.svelte';
    import '$lib/state/saved.svelte';
    import '$lib/state/project.svelte';

    let { children } = $props();

    editor.start();
    void startJobServices();

    /**
     * Unsaved edits stay open in the editor service, but leaving loses the
     * undo history. Browsers show their own wording.
     */
    function onbeforeunload(event: BeforeUnloadEvent) {
        if (openProjects().some((project) => project.unsaved)) event.preventDefault();
    }
</script>

<svelte:window {onbeforeunload} />

<svelte:head>
    <title>Odezva</title>
</svelte:head>

<div class="flex h-full flex-col">
    <TopBar />
    <LicenseNotice />
    <main class="flex min-h-0 flex-1 flex-col">
        {@render children()}
    </main>
</div>

{#if pendingDialog()}
    {@const request = pendingDialog()!}
    <ConfirmDialog {...request} />
{/if}
