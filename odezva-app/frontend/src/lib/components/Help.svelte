<script lang="ts">
    import type { Snippet } from 'svelte';
    import Icon from '@iconify/svelte';
    import helpIcon from '@iconify-icons/lucide/circle-help';
    import closeIcon from '@iconify-icons/lucide/x';

    /**
     * A help icon that opens its text in a window over the page, where it
     * can run long and be formatted: paragraphs, lists, `<b>`, `<code>`.
     */
    let { children, title }: { children: Snippet; title: string } = $props();

    let dialog = $state<HTMLDialogElement>();
</script>

<button
    type="button"
    class="text-faint hover:text-fg inline-flex shrink-0 rounded align-middle normal-case"
    aria-label="Help: {title}"
    title="Help: {title}"
    onclick={(event) => {
        // Inside a label, the click would reach its field too.
        event.preventDefault();
        event.stopPropagation();
        dialog?.showModal();
    }}>
    <Icon icon={helpIcon} class="size-3.5" />
</button>

<!-- A click on the backdrop, outside the box, closes it. -->
<dialog
    bind:this={dialog}
    aria-label={title}
    class="bg-panel border-line text-fg m-auto max-h-[80vh] w-[34rem] max-w-[calc(100vw-2rem)] rounded-lg border p-0 font-normal tracking-normal normal-case shadow-2xl backdrop:bg-black/40"
    onclick={(event) => {
        if (event.target === dialog) dialog?.close();
    }}>
    <div class="flex max-h-[80vh] flex-col">
        <div class="border-line flex items-center gap-2 border-b px-4 py-2.5">
            <Icon icon={helpIcon} class="text-accent size-4" />
            <h2 class="font-semibold">{title}</h2>
            <button
                type="button"
                class="btn btn-ghost btn-sm ml-auto size-7 px-0"
                aria-label="Close"
                onclick={() => dialog?.close()}>
                <Icon icon={closeIcon} class="size-4" />
            </button>
        </div>
        <div
            class="help-text text-muted grid gap-2.5 overflow-auto px-4 py-3 leading-relaxed select-text">
            {@render children()}
        </div>
    </div>
</dialog>

<style>
    .help-text :global(b) {
        color: var(--color-fg);
        font-weight: 600;
    }
    .help-text :global(ul) {
        display: grid;
        gap: 0.25rem;
        padding-left: 1.1rem;
        list-style: disc;
    }
    .help-text :global(code) {
        font-family: var(--font-mono, monospace);
        font-size: 0.92em;
        color: var(--color-fg);
    }
</style>
