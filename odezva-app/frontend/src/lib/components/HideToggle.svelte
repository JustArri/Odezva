<script lang="ts">
    import Icon from '@iconify/svelte';
    import eye from '@iconify-icons/lucide/eye';
    import eyeOff from '@iconify-icons/lucide/eye-off';
    import { ui } from '$lib/state/ui.svelte';

    /** A list row's eye: hides an element or excitation in the views, results' too. */
    let { projectId, entry }: { projectId: string; entry: string } = $props();

    const hidden = $derived(ui.hiddenDevices(projectId).includes(entry));
</script>

<button
    type="button"
    class={[
        'hover:text-fg shrink-0 rounded p-0.5',
        hidden
            ? 'text-accent'
            : 'text-muted opacity-0 group-hover:opacity-100 focus-visible:opacity-100'
    ]}
    title={hidden
        ? 'Hidden in the views, still in the model: click to show it'
        : 'Hide in the views; it stays in the model'}
    aria-label="Hidden in the views"
    aria-pressed={hidden}
    onclick={(event) => {
        event.stopPropagation();
        ui.toggleHiddenDevice(projectId, entry);
    }}>
    <Icon icon={hidden ? eyeOff : eye} class="size-3.5" />
</button>
