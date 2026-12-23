<script lang="ts" generics="T extends { id: number; name: string }">
    import type { Snippet } from 'svelte';
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import { ui } from '$lib/state/ui.svelte';
    import PaneResizer from './PaneResizer.svelte';

    let {
        title,
        items,
        selected,
        select,
        add,
        remove,
        addLabel = 'Add',
        row,
        footer,
        empty = 'None yet.'
    }: {
        title: string;
        items: T[];
        selected: number | null;
        /** Picks an entry, or none on Escape. */
        select: (id: number | null) => void;
        add?: () => void;
        /** Deletes the selected entry on Delete or Backspace; left out where it cannot be. */
        remove?: (item: T) => void;
        addLabel?: string;
        /** One entry's content. */
        row: Snippet<[T]>;

        /** Under the list, such as buttons that add entries. */
        footer?: Snippet;
        empty?: string;
    } = $props();

    /**
     * Delete or Backspace deletes the selected entry and Escape clears it,
     * from anywhere but a field being typed in, as in the geometry.
     */
    function windowKey(event: KeyboardEvent) {
        if (!['Delete', 'Backspace', 'Escape'].includes(event.key) || selected == null) return;
        if (event.defaultPrevented || event.ctrlKey || event.altKey || event.metaKey) return;
        const editing =
            event.target instanceof Element &&
            event.target.closest(
                'input, textarea, select, [contenteditable], [role="dialog"], dialog'
            );
        if (editing) return;
        const item = items.find((entry) => entry.id === selected);
        if (!item) return;
        if (event.key === 'Escape') {
            event.preventDefault();
            select(null);
        } else if (remove) {
            event.preventDefault();
            remove(item);
        }
    }

    function keydown(event: KeyboardEvent) {
        if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
        event.preventDefault();
        const index = items.findIndex((item) => item.id === selected);
        const next = index + (event.key === 'ArrowDown' ? 1 : -1);
        if (next >= 0 && next < items.length) select(items[next].id);
    }
</script>

<div class="border-line flex min-h-0 shrink-0 flex-col border-r" style:width="{ui.listWidth}px">
    <div class="border-line flex h-9 shrink-0 items-center gap-2 border-b px-3">
        <h2 class="font-semibold">{title}</h2>
        <span class="label">{items.length}</span>
        {#if add}
            <button
                type="button"
                class="btn btn-sm text-accent hover:bg-hover ml-auto gap-1"
                onclick={add}>
                <Icon icon={plus} class="size-3.5" />
                {addLabel}
            </button>
        {/if}
    </div>
    <ul
        class="flex min-h-0 flex-1 flex-col gap-px overflow-auto py-2 outline-none"
        role="listbox"
        aria-label={title}
        tabindex="0"
        onkeydown={keydown}>
        {#each items as item (item.id)}
            <li
                role="option"
                aria-selected={item.id === selected}
                class={[
                    'mx-2 cursor-pointer rounded-md px-2.5 py-1.5 transition-colors',
                    item.id === selected ? 'selected-row' : 'hover:bg-row'
                ]}
                onclick={() => select(item.id)}
                onkeydown={() => {}}>
                {@render row(item)}
            </li>
        {:else}
            <li class="px-3 py-2 text-muted">{empty}</li>
        {/each}
    </ul>
    {#if footer}
        <div class="border-line flex shrink-0 flex-wrap gap-1 border-t p-2">{@render footer()}</div>
    {/if}
</div>
<PaneResizer pane="list" />

<svelte:window onkeydown={windowKey} />
