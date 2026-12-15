<script lang="ts" generics="T extends { id: number; name: string }">
    import type { Snippet } from 'svelte';
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';

    let {
        title,
        items,
        selected,
        select,
        add,
        addLabel = 'Add',
        row,
        empty = 'None yet.'
    }: {
        title: string;
        items: T[];
        selected: number | null;
        select: (id: number) => void;
        add?: () => void;
        addLabel?: string;
        /** One entry's content. */
        row: Snippet<[T]>;
        empty?: string;
    } = $props();

    function keydown(event: KeyboardEvent) {
        if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
        event.preventDefault();
        const index = items.findIndex((item) => item.id === selected);
        const next = index + (event.key === 'ArrowDown' ? 1 : -1);
        if (next >= 0 && next < items.length) select(items[next].id);
    }
</script>

<div class="border-line flex min-h-0 w-72 shrink-0 flex-col border-r">
    <div class="border-line flex h-9 shrink-0 items-center gap-2 border-b px-3">
        <h2 class="font-semibold">{title}</h2>
        <span class="text-muted text-xs">{items.length}</span>
        {#if add}
            <button
                type="button"
                class="text-accent hover:bg-hover ml-auto inline-flex items-center gap-1 rounded px-2 py-0.5"
                onclick={add}>
                <Icon icon={plus} class="size-3.5" />
                {addLabel}
            </button>
        {/if}
    </div>
    <ul
        class="min-h-0 flex-1 overflow-auto py-1 outline-none"
        role="listbox"
        aria-label={title}
        tabindex="0"
        onkeydown={keydown}>
        {#each items as item (item.id)}
            <li
                role="option"
                aria-selected={item.id === selected}
                class={[
                    'cursor-pointer border-l-2 px-3 py-1.5',
                    item.id === selected
                        ? 'border-accent bg-accent-soft'
                        : 'hover:bg-hover border-transparent'
                ]}
                onclick={() => select(item.id)}
                onkeydown={() => {}}>
                {@render row(item)}
            </li>
        {:else}
            <li class="px-3 py-2 text-muted">{empty}</li>
        {/each}
    </ul>
</div>
