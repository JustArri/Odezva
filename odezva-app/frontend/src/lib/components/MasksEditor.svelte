<script lang="ts">
    import * as edits from '$lib/edits';
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import { errorMessage } from '$lib/api/fetch';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import type { Symmetry } from '$lib/generated/editor/models';
    import MaskCard, { parseSize, symmetries } from './MaskCard.svelte';
    import Help from './Help.svelte';

    let { store }: { store: ProjectStore } = $props();

    const masks = $derived(store.details?.masks ?? []);
    let name = $state('');
    let size = $state('8 × 8');
    let levels = $state(2);
    let symmetry = $state<Symmetry>('none');
    let addError = $state<string | null>(null);

    async function add(event: SubmitEvent) {
        event.preventDefault();
        addError = null;
        try {
            await edits.masks.create(store, {
                name: name.trim(),
                size: parseSize(size),
                levels,
                symmetry,
                value: ''
            });
            name = '';
        } catch (error) {
            addError = errorMessage(error);
        }
    }
</script>

<div class="flex max-w-5xl flex-col gap-3">
    <div class="flex items-center gap-3">
        <span class="label">{masks.length} {masks.length === 1 ? 'mask' : 'masks'}</span>
        <Help title="Masks">
            <p>
                A grid of cell states an array node reads: a copy in state 0 is left out, and
                <code>$m</code>
                gives each copy's state to its contents.
            </p>
            <ul>
                <li>Sweeps list masks by their value; optimizations search them.</li>
                <li>Click a cell to step its state; pale cells follow another by symmetry.</li>
            </ul>
        </Help>
    </div>
    {#each masks as mask (mask.id)}
        <MaskCard {store} {mask} />
    {:else}
        <p class="text-muted">No masks yet.</p>
    {/each}

    <form class="flex flex-wrap items-center gap-2" onsubmit={add}>
        <input
            class="control w-40 font-mono text-[13px]"
            placeholder="name"
            aria-label="New mask name"
            spellcheck="false"
            autocomplete="off"
            bind:value={name} />
        <input
            class="control w-24 font-mono text-[13px]"
            aria-label="New mask size"
            title="Cells per direction, such as 8 × 8"
            bind:value={size} />
        <input
            type="number"
            min="2"
            max="36"
            class="control w-16"
            aria-label="New mask levels"
            title="States per cell"
            bind:value={levels} />
        <select class="control w-40" aria-label="New mask symmetry" bind:value={symmetry}>
            {#each symmetries as option (option.value)}
                <option value={option.value}>{option.label}</option>
            {/each}
        </select>
        <button
            type="submit"
            class="btn btn-primary size-8 px-0"
            title="Add the mask, every cell in its top state"
            aria-label="Add the mask"
            disabled={!name.trim()}>
            <Icon icon={plus} class="size-4" />
        </button>
    </form>
    {#if addError}
        <p class="text-danger -mt-2 text-xs">{addError}</p>
    {/if}
</div>
