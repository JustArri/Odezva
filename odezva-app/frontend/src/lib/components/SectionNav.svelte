<script lang="ts">
    import Icon from '@iconify/svelte';
    import { page } from '$app/state';
    import { sections } from '$lib/sections';

    let {
        projectId,
        compact = false
    }: {
        projectId: string;
        /** Icons only, where a section has its own menu beside, such as the results. */
        compact?: boolean;
    } = $props();
</script>

<nav
    class={[
        'border-line bg-panel flex shrink-0 flex-col gap-px border-r py-2',
        compact ? 'w-12' : 'w-44'
    ]}
    aria-label="Project">
    {#each sections as section (section.id)}
        {@const active = page.params.section === section.id}
        <a
            href="/projects/{projectId}/{section.id}"
            class={[
                'mx-2 flex min-h-8 items-center gap-2.5 rounded-md px-2.5 py-1.5 transition-colors',
                active ? 'bg-accent-soft text-fg' : 'text-muted hover:bg-hover hover:text-fg'
            ]}
            aria-current={active ? 'page' : undefined}
            aria-label={compact ? section.label : undefined}
            title={compact ? section.label : undefined}>
            <Icon icon={section.icon} class={['size-4 shrink-0', active && 'text-accent']} />
            {#if !compact}{section.label}{/if}
        </a>
    {/each}
</nav>
