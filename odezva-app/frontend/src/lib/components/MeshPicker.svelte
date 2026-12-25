<script lang="ts">
    import Icon from '@iconify/svelte';
    import chevronDown from '@iconify-icons/lucide/chevron-down';
    import loaderCircle from '@iconify-icons/lucide/loader-circle';
    import triangleAlert from '@iconify-icons/lucide/triangle-alert';
    import info from '@iconify-icons/lucide/info';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import type { MeshLoader } from '$lib/state/meshLoader.svelte';

    /** How meshing a view's setup went, as an icon in the view's tools: it
     * turns while meshing and warns on an error. Hovering tells; clicking
     * opens the details and which setup's mesh is drawn. */
    let {
        store,
        loader,
        summary
    }: { store: ProjectStore; loader: MeshLoader<unknown>; summary: string | null } = $props();

    const setups = $derived(store.details?.setups ?? []);
    const status = $derived(
        store.dirty
            ? 'Check the project to see its mesh'
            : loader.error
              ? loader.error
              : loader.mesh && summary
                ? summary
                : loader.busy
                  ? 'Meshing…'
                  : ''
    );
    const failed = $derived(!store.dirty && !!loader.error);
    const name = $derived(setups.find((setup) => setup.id === loader.setupId)?.name ?? '');
    let open = $state(false);
</script>

<div class="relative">
    <button
        type="button"
        class={[
            'btn btn-ghost btn-sm bg-panel/80 size-7 px-0',
            failed ? 'text-danger' : store.dirty ? 'text-warn' : 'text-muted'
        ]}
        title="Mesh of {name}: {status}"
        aria-label="Mesh status"
        aria-expanded={open}
        onclick={() => (open = !open)}>
        <Icon
            icon={loader.busy && !store.dirty ? loaderCircle : failed ? triangleAlert : info}
            class={['size-3.5', loader.busy && !store.dirty && 'animate-spin']} />
    </button>
    {#if open}
        <div
            class="text-muted bg-panel border-line absolute top-0 right-full mr-1 w-max max-w-80 rounded-md border px-2 py-1 text-[11px] shadow"
            role="status">
            <div class="flex items-baseline gap-1.5">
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
                {:else}
                    <span class="text-fg whitespace-nowrap">{name}</span>
                {/if}
            </div>
            <div class={['tabular-nums', failed && 'text-danger']}>{status}</div>
        </div>
    {/if}
</div>
