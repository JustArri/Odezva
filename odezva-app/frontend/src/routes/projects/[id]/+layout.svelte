<script lang="ts">
    import { page } from '$app/state';
    import { openProject, projectsLoaded } from '$lib/state/projects.svelte';
    import { projectStore } from '$lib/state/project.svelte';
    import SectionNav from '$lib/components/SectionNav.svelte';
    import BottomPanel from '$lib/components/BottomPanel.svelte';
    import ProjectBar from '$lib/components/ProjectBar.svelte';
    import { provideProject } from '$lib/state/context';
    import GeometryView from '$lib/components/GeometryView.svelte';
    import GeometryView2D from '$lib/components/GeometryView2D.svelte';
    import { showsGeometry } from '$lib/sections';
    import { ui } from '$lib/state/ui.svelte';

    let { children } = $props();

    const id = $derived(page.params.id ?? '');
    const summary = $derived(openProject(id));
    const store = $derived(summary ? projectStore(id) : null);

    provideProject(() => store);
</script>

<svelte:head>
    <title>{summary ? `${summary.name} · Odezva` : 'Odezva'}</title>
</svelte:head>

{#if store?.details}
    <div class="flex min-h-0 flex-1">
        <SectionNav projectId={id} />
        <div class="flex min-w-0 flex-1 flex-col">
            <ProjectBar {store} />
            {#if showsGeometry(page.params.section) && ui.geometryOpen}
                {#if store.details.domain.dimension === 'two'}
                    <GeometryView2D {store} />
                {:else}
                    <GeometryView {store} />
                {/if}
            {/if}
            <div class="min-h-0 flex-1 overflow-auto">
                {@render children()}
            </div>
        </div>
    </div>
    <BottomPanel {store} />
{:else if store?.error}
    <div class="p-8">
        <h1 class="text-base font-semibold">The project could not be loaded</h1>
        <p class="text-danger mt-2">{store.error}</p>
    </div>
{:else if projectsLoaded() && !summary}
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
