<script lang="ts">
    import { page } from '$app/state';
    import { projectStore } from '$lib/state/project.svelte';
    import ProjectSettings from '$lib/components/ProjectSettings.svelte';
    import MaterialsEditor from '$lib/components/MaterialsEditor.svelte';
    import DomainEditor from '$lib/components/DomainEditor.svelte';
    import GeometryEditor from '$lib/components/GeometryEditor.svelte';
    import ElementsEditor from '$lib/components/ElementsEditor.svelte';
    import SignalsEditor from '$lib/components/SignalsEditor.svelte';
    import ExcitationsEditor from '$lib/components/ExcitationsEditor.svelte';
    import OutputsEditor from '$lib/components/OutputsEditor.svelte';
    import SetupsEditor from '$lib/components/SetupsEditor.svelte';
    import SweepsEditor from '$lib/components/SweepsEditor.svelte';
    import OptimizationsEditor from '$lib/components/OptimizationsEditor.svelte';
    import JobsSection from '$lib/components/JobsSection.svelte';
    import ResultsSection from '$lib/components/ResultsSection.svelte';

    let { data } = $props();

    const store = $derived(projectStore(page.params.id ?? ''));
</script>

{#if data.section.id === 'project'}
    <ProjectSettings {store} />
{:else if data.section.id === 'materials'}
    <MaterialsEditor {store} />
{:else if data.section.id === 'domain'}
    <DomainEditor {store} />
{:else if data.section.id === 'geometry'}
    <GeometryEditor {store} />
{:else if data.section.id === 'elements'}
    <ElementsEditor {store} />
{:else if data.section.id === 'signals'}
    <SignalsEditor {store} />
{:else if data.section.id === 'excitations'}
    <ExcitationsEditor {store} />
{:else if data.section.id === 'outputs'}
    <OutputsEditor {store} />
{:else if data.section.id === 'setups'}
    <SetupsEditor {store} />
{:else if data.section.id === 'sweeps'}
    <SweepsEditor {store} />
{:else if data.section.id === 'optimizations'}
    <OptimizationsEditor {store} />
{:else if data.section.id === 'jobs'}
    <JobsSection {store} />
{:else if data.section.id === 'results'}
    <ResultsSection {store} />
{/if}
