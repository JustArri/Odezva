<script lang="ts">
    import Icon from '@iconify/svelte';
    import collapseIcon from '@iconify-icons/lucide/panel-left-close';
    import expandIcon from '@iconify-icons/lucide/panel-left-open';
    import { page } from '$app/state';
    import { sections } from '$lib/sections';
    import { ui } from '$lib/state/ui.svelte';

    let {
        projectId,
        beside = false
    }: {
        projectId: string;
        /** A section with its own list beside, such as the results, which starts collapsed. */
        beside?: boolean;
    } = $props();

    const compact = $derived(ui.menuCollapsed(beside));
</script>

<nav
    class={[
        'border-line bg-panel flex min-h-0 shrink-0 flex-col border-r py-2',
        // 1 px over 48 for the border, so the 32 px links center whole.
        compact ? 'w-[49px]' : 'w-44'
    ]}
    aria-label="Project">
    <!-- Scrolls when the window is short; no scrollbar, so the icons stay centered. -->
    <div class="flex min-h-0 flex-1 [scrollbar-width:none] flex-col gap-px overflow-y-auto">
        {#each sections as section (section.id)}
            {@const active = page.params.section === section.id}
            <a
                href="/projects/{projectId}/{section.id}"
                class={[
                    'mx-2 flex min-h-8 shrink-0 items-center gap-2.5 rounded-md py-1.5 transition-colors',
                    compact ? 'justify-center' : 'px-2.5',
                    active ? 'bg-accent-soft text-fg' : 'text-muted hover:bg-hover hover:text-fg'
                ]}
                aria-current={active ? 'page' : undefined}
                aria-label={compact ? section.label : undefined}
                title={compact ? section.label : undefined}>
                <Icon icon={section.icon} class={['size-4 shrink-0', active && 'text-accent']} />
                {#if !compact}{section.label}{/if}
            </a>
        {/each}
    </div>
    <button
        type="button"
        class={[
            'text-muted hover:bg-hover hover:text-fg mx-2 mt-1 flex min-h-8 shrink-0 items-center gap-2.5 rounded-md py-1.5 text-xs',
            compact ? 'justify-center' : 'px-2.5'
        ]}
        aria-label={compact ? 'Expand the menu' : 'Collapse the menu'}
        title={compact ? 'Expand the menu' : 'Collapse the menu'}
        aria-expanded={!compact}
        onclick={() => ui.setMenuCollapsed(beside, !compact)}>
        <Icon icon={compact ? expandIcon : collapseIcon} class="size-4 shrink-0" />
        {#if !compact}Collapse{/if}
    </button>
</nav>
