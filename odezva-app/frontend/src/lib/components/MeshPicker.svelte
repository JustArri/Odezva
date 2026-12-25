<script lang="ts">
    import Icon from '@iconify/svelte';
    import chevronDown from '@iconify-icons/lucide/chevron-down';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import type { MeshLoader } from '$lib/state/meshLoader.svelte';

    /** Which setup's mesh a view draws, and how meshing it went. */
    let {
        store,
        loader,
        summary
    }: { store: ProjectStore; loader: MeshLoader<unknown>; summary: string | null } = $props();

    const setups = $derived(store.details?.setups ?? []);
</script>

<div
    class="text-muted bg-panel border-line flex shrink-0 items-baseline gap-1.5 border-t px-2 py-1 text-[11px]">
    <span class="whitespace-nowrap">Mesh of</span>
    {#if setups.length > 1}
        <span class="relative inline-flex items-center whitespace-nowrap">
            <select
                class="text-fg hover:text-accent focus-visible:text-accent cursor-pointer appearance-none bg-transparent pr-3 text-[11px] outline-none"
                aria-label="Setup whose mesh is shown"
                value={loader.setupId}
                onchange={(event) => loader.pick(Number(event.currentTarget.value))}>
                {#each setups as setup (setup.id)}
                    <option value={setup.id}>{setup.name}</option>
                {/each}
            </select>
            <Icon
                icon={chevronDown}
                class="text-muted pointer-events-none absolute right-0 size-2.5" />
        </span>
    {:else if setups.length}
        <span class="text-fg whitespace-nowrap">{setups[0].name}</span>
    {/if}
    <span class="min-w-0 tabular-nums">
        {#if store.dirty}
            · check the project to see its mesh
        {:else if loader.error}
            · <span class="text-danger">{loader.error}</span>
        {:else if loader.mesh && summary}
            · {summary}
        {:else if loader.busy}
            · meshing…
        {/if}
    </span>
</div>
