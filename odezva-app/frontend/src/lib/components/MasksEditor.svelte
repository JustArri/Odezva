<script lang="ts">
    import * as edits from '$lib/edits';
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import trash from '@iconify-icons/lucide/trash-2';
    import help from '@iconify-icons/lucide/circle-help';
    import { errorMessage } from '$lib/api/fetch';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import type { MaskInfo, MaskPatch, Symmetry } from '$lib/generated/editor/models';
    import MaskGrid from './MaskGrid.svelte';
    import TextCell from './TextCell.svelte';

    let { store }: { store: ProjectStore } = $props();

    const masks = $derived(store.details?.masks ?? []);
    const symmetries: { value: Symmetry; label: string }[] = [
        { value: 'none', label: 'None' },
        { value: 'mirror-x', label: 'Mirror x' },
        { value: 'mirror-y', label: 'Mirror y' },
        { value: 'mirror-xy', label: 'Mirror x and y' },
        { value: 'diagonal', label: 'Diagonal' },
        { value: 'c4', label: 'C4 (rotations)' },
        { value: 'c4v', label: 'C4v (square)' }
    ];

    const STATES = '0123456789abcdefghijklmnopqrstuvwxyz';
    const char = (state: number) => STATES[state] ?? '0';
    const levelsOf = (mask: MaskInfo) => mask.levels ?? 2;
    const parseSize = (text: string) =>
        text
            .split(/[×x*,\s]+/i)
            .filter(Boolean)
            .map((part) => Number(part));

    let failure = $state<string | null>(null);

    async function update(mask: MaskInfo, patch: MaskPatch) {
        failure = null;
        try {
            await edits.masks.update(store, mask.id, patch);
        } catch (error) {
            failure = errorMessage(error);
            throw error;
        }
    }

    const setValue = (mask: MaskInfo, value: string) => update(mask, { value }).catch(() => {});
    const mapStates = (mask: MaskInfo, next: (state: number, index: number) => number) =>
        setValue(
            mask,
            [...(mask.value ?? '')].map((c, index) => char(next(STATES.indexOf(c), index))).join('')
        );

    function pick(mask: MaskInfo, free: number) {
        mapStates(mask, (state, index) => (index === free ? (state + 1) % levelsOf(mask) : state));
    }

    async function remove(mask: MaskInfo) {
        try {
            await edits.masks.remove(store, mask.id);
        } catch (error) {
            await ask('Could not delete', errorMessage(error), []);
        }
    }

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
        <span
            class="text-faint hover:text-fg flex items-center"
            title="A grid of cell states an array node reads: a copy in state 0 is left out, and $m gives each copy's state to its contents. Sweeps list masks by their value; optimizations search them. Click a cell to step its state; pale cells follow another by symmetry.">
            <Icon icon={help} class="size-3.5" />
        </span>
    </div>
    {#if failure}
        <p class="text-danger text-xs">{failure}</p>
    {/if}

    {#each masks as mask (mask.id)}
        <section class="border-line flex flex-wrap gap-4 rounded-md border p-3">
            <MaskGrid
                size={mask.size}
                states={mask.states}
                levels={levelsOf(mask)}
                freeCell={mask.free_cell}
                cell={Math.max(8, Math.min(20, Math.floor(240 / Math.max(...mask.size))))}
                onpick={(free) => pick(mask, free)} />
            <div class="flex min-w-72 flex-1 flex-col gap-2">
                <div class="flex items-center gap-2">
                    <div class="w-44">
                        <TextCell
                            label="Name of mask {mask.name}"
                            mono
                            value={mask.name}
                            commit={(value) => update(mask, { name: value.trim() })} />
                    </div>
                    <button
                        type="button"
                        class="text-faint hover:bg-danger-soft hover:text-danger ml-auto rounded p-1.5"
                        aria-label="Delete {mask.name}"
                        title="Delete"
                        onclick={() => remove(mask)}>
                        <Icon icon={trash} class="size-4" />
                    </button>
                </div>
                <div class="grid grid-cols-[auto_1fr] items-center gap-x-3 gap-y-1.5 text-xs">
                    <span class="text-muted">Size</span>
                    <div class="w-32">
                        <TextCell
                            label="Size of {mask.name}"
                            mono
                            value={mask.size.join(' × ')}
                            commit={(value) => update(mask, { size: parseSize(value) })} />
                    </div>
                    <span class="text-muted">Levels</span>
                    <input
                        type="number"
                        min="2"
                        max="36"
                        class="control w-20"
                        aria-label="Levels of {mask.name}"
                        value={levelsOf(mask)}
                        onchange={(event) =>
                            update(mask, { levels: Number(event.currentTarget.value) }).catch(
                                () => {}
                            )} />
                    <span class="text-muted">Symmetry</span>
                    <select
                        class="control w-44"
                        aria-label="Symmetry of {mask.name}"
                        value={mask.symmetry ?? 'none'}
                        onchange={(event) =>
                            update(mask, {
                                symmetry: event.currentTarget.value as Symmetry
                            }).catch(() => {})}>
                        {#each symmetries as option (option.value)}
                            <option value={option.value}>{option.label}</option>
                        {/each}
                    </select>
                </div>
                <div class="flex flex-wrap gap-1.5">
                    <button
                        type="button"
                        class="btn btn-sm"
                        onclick={() =>
                            mapStates(mask, () => Math.floor(Math.random() * levelsOf(mask)))}>
                        Random
                    </button>
                    <button
                        type="button"
                        class="btn btn-sm"
                        onclick={() => mapStates(mask, () => 0)}>
                        Clear
                    </button>
                    <button
                        type="button"
                        class="btn btn-sm"
                        onclick={() => mapStates(mask, () => levelsOf(mask) - 1)}>
                        Fill
                    </button>
                    <button
                        type="button"
                        class="btn btn-sm"
                        onclick={() => mapStates(mask, (state) => levelsOf(mask) - 1 - state)}>
                        Invert
                    </button>
                </div>
                <div class="flex flex-col gap-1">
                    <span class="text-muted text-xs">
                        Value · {mask.free} free of {mask.states.length} cells
                    </span>
                    <TextCell
                        label="Value of {mask.name}"
                        mono
                        value={mask.value ?? ''}
                        commit={(value) => update(mask, { value })} />
                </div>
            </div>
        </section>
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
