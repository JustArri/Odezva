<script lang="ts">
    import type { Snippet } from 'svelte';
    import Icon from '@iconify/svelte';
    import open from '@iconify-icons/lucide/panel-right-open';
    import close from '@iconify-icons/lucide/panel-right-close';
    import { ui } from '$lib/state/ui.svelte';

    let {
        button = 'top-1.5 right-1.5',
        mode,
        children
    }: {
        /** Where the button stands in the view, as position classes. */
        button?: string;
        /** What the view is, a switch at its top middle, which changes the whole view. */
        mode?: Snippet;
        children: Snippet;
    } = $props();

    /** N shows or hides the controls, as in Blender, unless a field is being typed in. */
    function onkeydown(event: KeyboardEvent) {
        if (event.key.toLowerCase() !== 'n' || event.defaultPrevented || event.repeat) return;
        if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
        const target = event.target as HTMLElement | null;
        if (target?.closest('input, textarea, select, [contenteditable]')) return;
        // Handled once even when two views are open.
        event.preventDefault();
        ui.viewPanel = !ui.viewPanel;
    }
</script>

<svelte:window {onkeydown} />

<!-- A view's controls over its right side, as Blender's sidebar over its viewport; the
button shows or hides them, remembered. -->
<button
    type="button"
    class={['btn btn-ghost btn-sm bg-panel/80 absolute z-10 size-7 px-0', button]}
    title={ui.viewPanel ? 'Hide the controls (N)' : 'Show the controls (N)'}
    aria-keyshortcuts="N"
    aria-label={ui.viewPanel ? 'Hide the controls' : 'Show the controls'}
    aria-expanded={ui.viewPanel}
    onclick={() => (ui.viewPanel = !ui.viewPanel)}>
    <Icon icon={ui.viewPanel ? close : open} class="size-3.5" />
</button>
{#if mode}
    <div class="absolute top-1.5 left-1/2 z-10 -translate-x-1/2">{@render mode()}</div>
{/if}
{#if ui.viewPanel}
    <div
        class="view-panel absolute top-10 right-1.5 z-10 grid max-h-[calc(100%-7.5rem)] w-72 max-w-[calc(100%-1rem)] content-start gap-2 overflow-y-auto overscroll-contain">
        {@render children()}
    </div>
{/if}

<style>
    /* The cards scroll as one, as Blender's sidebar does, with no bar standing beside them
    over the view: a thin one shows only while the pointer is over the cards. */
    .view-panel {
        scrollbar-width: thin;
        scrollbar-color: transparent transparent;
        scrollbar-gutter: auto;
    }
    .view-panel:hover {
        scrollbar-color: var(--c-line-strong) transparent;
    }
</style>
