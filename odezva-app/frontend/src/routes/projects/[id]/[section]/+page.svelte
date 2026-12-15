<script lang="ts">
    import { page } from '$app/state';
    import { projectStore } from '$lib/state/project.svelte';
    import Placeholder from '$lib/components/Placeholder.svelte';
    import ProjectSettings from '$lib/components/ProjectSettings.svelte';
    import ParametersEditor from '$lib/components/ParametersEditor.svelte';
    import MaterialsEditor from '$lib/components/MaterialsEditor.svelte';
    import DomainEditor from '$lib/components/DomainEditor.svelte';
    import ObjectsEditor from '$lib/components/ObjectsEditor.svelte';
    import SignalsEditor from '$lib/components/SignalsEditor.svelte';
    import ExcitationsEditor from '$lib/components/ExcitationsEditor.svelte';
    import OutputsEditor from '$lib/components/OutputsEditor.svelte';
    import SetupsEditor from '$lib/components/SetupsEditor.svelte';
    import JobsSection from '$lib/components/JobsSection.svelte';

    let { data } = $props();

    const store = $derived(projectStore(page.params.id ?? ''));
</script>

{#if data.section.id === 'project'}
    <ProjectSettings {store} />
{:else if data.section.id === 'parameters'}
    <ParametersEditor {store} />
{:else if data.section.id === 'materials'}
    <MaterialsEditor {store} />
{:else if data.section.id === 'domain'}
    <DomainEditor {store} />
{:else if data.section.id === 'objects'}
    <ObjectsEditor {store} />
{:else if data.section.id === 'signals'}
    <SignalsEditor {store} />
{:else if data.section.id === 'excitations'}
    <ExcitationsEditor {store} />
{:else if data.section.id === 'outputs'}
    <OutputsEditor {store} />
{:else if data.section.id === 'setups'}
    <SetupsEditor {store} />
{:else if data.section.id === 'jobs'}
    <JobsSection {store} />
{:else}
    <Placeholder title={data.section.label}>
        This editor comes in a later step of the GUI plan (docs/gui.md).
    </Placeholder>
{/if}
