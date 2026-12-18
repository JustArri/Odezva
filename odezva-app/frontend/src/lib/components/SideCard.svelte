<script lang="ts">
    import type { Snippet } from 'svelte';
    import Icon from '@iconify/svelte';
    import chevron from '@iconify-icons/lucide/chevron-right';
    import { ui } from '$lib/state/ui.svelte';

    let {
        name,
        title,
        closed = false,
        note,
        children
    }: {
        /** The name it is remembered open or folded by. */
        name: string;
        title: string;
        /** Whether it starts folded. */
        closed?: boolean;
        /** A short summary beside the title, shown while folded too. */
        note?: string;
        children: Snippet;
    } = $props();

    const open = $derived(ui.cardOpen(name, closed));
</script>

<!-- A panel of controls whose header folds it, as in Blender's side panels. -->
<section class="border-line bg-panel rounded-md border" aria-label={title}>
    <button
        type="button"
        class="hover:text-fg text-muted flex w-full items-center gap-1.5 px-2 py-1.5 text-left text-xs font-medium"
        aria-expanded={open}
        onclick={() => ui.setCardOpen(name, !open)}>
        <Icon
            icon={chevron}
            class={['size-3.5 shrink-0 transition-transform', open && 'rotate-90']} />
        <span class="text-fg">{title}</span>
        {#if note}<span class="text-faint truncate font-normal">{note}</span>{/if}
    </button>
    {#if open}
        <div class="border-line grid gap-2 border-t px-2 py-2 text-xs">
            {@render children()}
        </div>
    {/if}
</section>
