<script lang="ts">
    import Placeholder from '$lib/components/Placeholder.svelte';

    let { data } = $props();
</script>

<Placeholder title={data.section.label}>
    This editor comes in a later step of the GUI plan (docs/gui.md).
</Placeholder>
