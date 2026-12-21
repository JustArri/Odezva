<script lang="ts" module>
    import type { Symmetry } from '$lib/generated/editor/models';

    export const symmetries: { value: Symmetry; label: string }[] = [
        { value: 'none', label: 'None' },
        { value: 'mirror-x', label: 'Mirror x' },
        { value: 'mirror-y', label: 'Mirror y' },
        { value: 'mirror-xy', label: 'Mirror x and y' },
        { value: 'diagonal', label: 'Diagonal' },
        { value: 'c4', label: 'C4 (rotations)' },
        { value: 'c4v', label: 'C4v (square)' }
    ];

    /** A size typed as `8 × 8`, `8x8` or `8, 8`. */
    export const parseSize = (text: string) =>
        text
            .split(/[×x*,\s]+/i)
            .filter(Boolean)
            .map((part) => Number(part));
</script>

<script lang="ts">
    import * as edits from '$lib/edits';
    import Icon from '@iconify/svelte';
    import trash from '@iconify-icons/lucide/trash-2';
    import { errorMessage } from '$lib/api/fetch';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import type { MaskInfo, MaskPatch } from '$lib/generated/editor/models';
    import MaskGrid from './MaskGrid.svelte';
    import TextCell from './TextCell.svelte';

    let {
        store,
        mask,
        compact = false
    }: {
        store: ProjectStore;
        mask: MaskInfo;
        /** Without its name and delete button, for an array's panel. */
        compact?: boolean;
    } = $props();

    const STATES = '0123456789abcdefghijklmnopqrstuvwxyz';
    const char = (state: number) => STATES[state] ?? '0';
    const levels = $derived(mask.levels ?? 2);
    let failure = $state<string | null>(null);

    async function update(patch: MaskPatch) {
        failure = null;
        try {
            await edits.masks.update(store, mask.id, patch);
        } catch (error) {
            failure = errorMessage(error);
            throw error;
        }
    }

    const mapStates = (next: (state: number, index: number) => number) =>
        update({
            value: [...(mask.value ?? '')]
                .map((c, index) => char(next(STATES.indexOf(c), index)))
                .join('')
        }).catch(() => {});

    const pick = (free: number) =>
        mapStates((state, index) => (index === free ? (state + 1) % levels : state));

    async function remove() {
        try {
            await edits.masks.remove(store, mask.id);
        } catch (error) {
            await ask('Could not delete', errorMessage(error), []);
        }
    }
</script>

<section
    class={[
        'flex flex-wrap gap-4',
        !compact && 'border-line rounded-md border p-3',
        compact && 'flex-col'
    ]}>
    <MaskGrid
        size={mask.size}
        states={mask.states}
        {levels}
        freeCell={mask.free_cell}
        cell={Math.max(8, Math.min(compact ? 16 : 20, Math.floor(240 / Math.max(...mask.size))))}
        onpick={pick} />
    <div class={['flex flex-1 flex-col gap-2', !compact && 'min-w-72']}>
        {#if failure}
            <p class="text-danger text-xs">{failure}</p>
        {/if}
        {#if !compact}
            <div class="flex items-center gap-2">
                <div class="w-44">
                    <TextCell
                        label="Name of mask {mask.name}"
                        mono
                        value={mask.name}
                        commit={(value) => update({ name: value.trim() })} />
                </div>
                <button
                    type="button"
                    class="text-faint hover:bg-danger-soft hover:text-danger ml-auto rounded p-1.5"
                    aria-label="Delete {mask.name}"
                    title="Delete"
                    onclick={remove}>
                    <Icon icon={trash} class="size-4" />
                </button>
            </div>
        {/if}
        <div class="grid grid-cols-[auto_1fr] items-center gap-x-3 gap-y-1.5 text-xs">
            <span class="text-muted">Size</span>
            <div class="w-32">
                <TextCell
                    label="Size of {mask.name}"
                    mono
                    value={mask.size.join(' × ')}
                    commit={(value) => update({ size: parseSize(value) })} />
            </div>
            <span class="text-muted">Levels</span>
            <input
                type="number"
                min="2"
                max="36"
                class="control w-20"
                aria-label="Levels of {mask.name}"
                value={levels}
                onchange={(event) =>
                    update({ levels: Number(event.currentTarget.value) }).catch(() => {})} />
            <span class="text-muted">Symmetry</span>
            <select
                class="control w-44"
                aria-label="Symmetry of {mask.name}"
                value={mask.symmetry ?? 'none'}
                onchange={(event) =>
                    update({ symmetry: event.currentTarget.value as Symmetry }).catch(() => {})}>
                {#each symmetries as option (option.value)}
                    <option value={option.value}>{option.label}</option>
                {/each}
            </select>
        </div>
        <div class="flex flex-wrap gap-1.5">
            <button
                type="button"
                class="btn btn-sm"
                onclick={() => mapStates(() => Math.floor(Math.random() * levels))}>
                Random
            </button>
            <button type="button" class="btn btn-sm" onclick={() => mapStates(() => 0)}>
                Clear
            </button>
            <button type="button" class="btn btn-sm" onclick={() => mapStates(() => levels - 1)}>
                Fill
            </button>
            <button
                type="button"
                class="btn btn-sm"
                onclick={() => mapStates((state) => levels - 1 - state)}>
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
                commit={(value) => update({ value })} />
        </div>
    </div>
</section>
