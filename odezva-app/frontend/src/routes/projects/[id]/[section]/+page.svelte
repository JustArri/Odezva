<script lang="ts">
    import { page } from '$app/state';
    import { projectStore } from '$lib/state/project.svelte';
    import Placeholder from '$lib/components/Placeholder.svelte';
    import ProjectSettings from '$lib/components/ProjectSettings.svelte';
    import ParametersEditor from '$lib/components/ParametersEditor.svelte';
    import MaterialsEditor from '$lib/components/MaterialsEditor.svelte';
    import DomainEditor from '$lib/components/DomainEditor.svelte';
    import ObjectsEditor from '$lib/components/ObjectsEditor.svelte';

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
{:else}
    <Placeholder title={data.section.label}>
        This editor comes in a later step of the GUI plan (docs/gui.md).
    </Placeholder>
{/if}
