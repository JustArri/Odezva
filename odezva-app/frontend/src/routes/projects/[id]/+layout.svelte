<script lang="ts">
    import { page } from '$app/state';
    import { openProject, projectsLoaded } from '$lib/state/projects.svelte';
    import SectionNav from '$lib/components/SectionNav.svelte';
    import BottomPanel from '$lib/components/BottomPanel.svelte';

    let { children } = $props();

    const id = $derived(page.params.id ?? '');
    const project = $derived(openProject(id));
</script>

<svelte:head>
    <title>{project ? `${project.name} · Odezva` : 'Odezva'}</title>
</svelte:head>

{#if project}
    <div class="flex min-h-0 flex-1">
        <SectionNav projectId={id} />
        <div class="flex min-w-0 flex-1 flex-col">
            <div
                class="border-line bg-inset text-faint flex h-28 shrink-0 items-center justify-center border-b text-xs">
                Geometry view
            </div>
            <div class="min-h-0 flex-1 overflow-auto">
                {@render children()}
            </div>
        </div>
    </div>
    <BottomPanel projectId={id} />
{:else if projectsLoaded()}
    <div class="p-8">
        <h1 class="text-base font-semibold">This project is not open</h1>
        <p class="text-muted mt-2">
            It was closed, or the server restarted. <a href="/" class="text-accent hover:underline">
                Back to projects
            </a>
        </p>
    </div>
{:else}
    <p class="text-muted p-8">Loading…</p>
{/if}
