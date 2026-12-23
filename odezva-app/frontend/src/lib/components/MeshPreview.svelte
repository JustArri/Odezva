<script lang="ts">
    import Help from './Help.svelte';
    import { errorMessage } from '$lib/api/fetch';
    import type { SetupId } from '$lib/generated/editor/models';
    import type { DiagnosticResultArray, MesherInfo } from '$lib/generated/runtime/models';
    import { meshSetup } from '$lib/state/jobs.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import {
        formatNumber,
        frequencyScale,
        frequencyUnits,
        lengthScale,
        lengthUnits,
        timeScale,
        timeUnits
    } from '$lib/units';

    let {
        store,
        setup,
        mesher,
        changed
    }: {
        store: ProjectStore;
        setup: SetupId;
        mesher: MesherInfo | undefined;
        /** Anything whose change makes a shown mesh stale. */
        changed: unknown;
    } = $props();

    const units = $derived(store.details!.units);

    let mesh = $state<DiagnosticResultArray | null>(null);
    let error = $state<string | null>(null);
    let busy = $state(false);

    // A mesh of other settings or another model is no longer this setup's.
    $effect(() => {
        void setup;
        void JSON.stringify(changed);
        void store.model?.revision;
        mesh = null;
        error = null;
        // An answer still on its way is for what was before.
        request++;
        busy = false;
    });

    let request = 0;

    async function preview() {
        const mine = ++request;
        busy = true;
        error = null;
        try {
            const answer = await meshSetup(store.id, setup);
            if (mine === request) mesh = answer;
        } catch (caught) {
            if (mine !== request) return;
            mesh = null;
            error = errorMessage(caught);
        } finally {
            if (mine === request) busy = false;
        }
    }

    /** A value of the mesh in the project's units. */
    function shown(name: string): string {
        const value = mesh?.values[name];
        if (value == null) return '–';
        if (typeof value === 'string') return value;
        const [scale, unit] =
            value.unit === 's'
                ? [timeScale[units.time], timeUnits[units.time]]
                : value.unit === 'm'
                  ? [lengthScale[units.length], lengthUnits[units.length]]
                  : value.unit === 'Hz'
                    ? [frequencyScale[units.frequency], frequencyUnits[units.frequency]]
                    : [1, value.unit];
        return `${formatNumber(value.value / scale)}${unit ? ` ${unit}` : ''}`;
    }

    /** What each time monitor will take, as the solver estimates it. */
    const monitors = $derived(
        Object.entries(mesh?.values ?? {}).flatMap(([key, value]) =>
            key.startsWith('monitor: ') && typeof value === 'string'
                ? [[key.slice('monitor: '.length), value] as const]
                : []
        )
    );

    /** The smallest and largest cell, in the project's length unit. */
    const sizes = $derived.by(() => {
        // One array in 1D, one per axis in 2D and 3D.
        const values = ['cell_size', 'cell_size_x', 'cell_size_y', 'cell_size_z'].flatMap(
            (name) => {
                const array = mesh?.arrays[name];
                return array && array.dtype === 'real' ? (array.values as number[]) : [];
            }
        );
        if (!values.length) return null;
        const scale = lengthScale[units.length];
        const unit = lengthUnits[units.length];
        const low = Math.min(...values) / scale;
        const high = Math.max(...values) / scale;
        return `${formatNumber(low)} to ${formatNumber(high)} ${unit}`;
    });
</script>

<div class="border-line grid gap-2 rounded-md border p-3">
    <div class="flex items-center gap-2">
        <button type="button" class="btn btn-secondary" disabled={busy} onclick={preview}>
            {busy ? 'Meshing…' : 'Preview mesh'}
        </button>
        <span class="text-muted text-xs">
            {mesher ? `With ${mesher.name}, ` : ''}as a run of the updated model would mesh it,
            without solving.
        </span>
        <Help title="Mesh preview">
            <p>Ask a run for the Mesh diagnostic to plot cell sizes along z with its results.</p>
        </Help>
    </div>
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}
    {#if mesh}
        <dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-xs">
            <dt class="text-muted">Cells</dt>
            <dd class="tabular-nums">{shown('cells')}</dd>
            <dt class="text-muted">Nodes</dt>
            <dd class="tabular-nums">{shown('nodes')}</dd>
            <dt class="text-muted">Cell sizes</dt>
            <dd class="tabular-nums">{sizes ?? '–'}</dd>
            <dt class="text-muted">Fewest cells per wavelength</dt>
            <dd class="tabular-nums">
                {shown('fewest_cells_per_wavelength')} at {shown('max_frequency')}
            </dd>
            <dt class="text-muted">Time step</dt>
            <dd class="tabular-nums">{shown('dt')}</dd>
            {#each monitors as [name, text] (name)}
                <dt class="text-muted">{name}</dt>
                <dd>{text}</dd>
            {/each}
        </dl>
    {/if}
</div>
