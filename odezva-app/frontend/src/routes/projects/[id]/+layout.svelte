<script lang="ts">
    import { page } from '$app/state';
    import { openProject, projectsLoaded } from '$lib/state/projects.svelte';
    import { projectStore } from '$lib/state/project.svelte';
    import SectionNav from '$lib/components/SectionNav.svelte';
    import BottomPanel from '$lib/components/BottomPanel.svelte';
    import ProjectBar from '$lib/components/ProjectBar.svelte';
    import { provideProject } from '$lib/state/context';
    import GeometryView from '$lib/components/GeometryView.svelte';
    import Canvas2D from '$lib/components/Canvas2D.svelte';
    import { provideWorkspace } from '$lib/state/workspace';
    import { showsGeometry } from '$lib/sections';
    import { ui } from '$lib/state/ui.svelte';

    let { children } = $props();

    const id = $derived(page.params.id ?? '');
    const summary = $derived(openProject(id));
    const store = $derived(summary ? projectStore(id) : null);

    provideProject(() => store);

    /** 2D projects edit on a canvas between each section's list and form. */
    const workspace = $derived(
        store?.details?.domain.dimension === 'two' &&
            showsGeometry(page.params.section) &&
            ui.geometryOpen
    );
    provideWorkspace(() => (workspace ? canvas : null));
</script>

{#snippet canvas()}
    {#if store}
        <Canvas2D {store} />
    {/if}
{/snippet}

<svelte:head>
    <title>{summary ? `${summary.name} · Odezva` : 'Odezva'}</title>
</svelte:head>

{#if store?.details}
    <div class="flex min-h-0 flex-1">
        <SectionNav projectId={id} />
        <div class="flex min-w-0 flex-1 flex-col">
            <ProjectBar {store} />
            {#if showsGeometry(page.params.section) && ui.geometryOpen && store.details.domain.dimension !== 'two'}
                <GeometryView {store} />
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
