<script lang="ts">
    import type { Job, OutputResultArrayRef, ResultsArrayRef } from '$lib/generated/runtime/models';
    import { errorMessage } from '$lib/api/fetch';
    import type { NpyArray } from '$lib/api/npy';
    import { terminalLabel } from '$lib/excitations';
    import { complexPart, loadArray, scaled } from '$lib/results';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { frequencyScale, frequencyUnits } from '$lib/units';
    import Plot, { type PlotSeries } from './Plot.svelte';

    let {
        store,
        job,
        results,
        result
    }: {
        store: ProjectStore;
        job: Job;
        results: ResultsArrayRef;
        /** A result of one point; the others' of the same output are drawn with it. */
        result: OutputResultArrayRef;
    } = $props();

    const points = $derived(results.points ?? []);
    /** The same output's result at every point that finished, in point order. */
    const peers = $derived(
        results.outputs
            .filter(
                (entry) =>
                    entry.point != null &&
                    entry.output === result.output &&
                    (entry.copy ?? 0) === (result.copy ?? 0) &&
                    JSON.stringify(entry.terminal) === JSON.stringify(result.terminal) &&
                    entry.data.type === result.data.type
            )
            .sort((a, b) => a.point! - b.point!)
    );
    const label = (point: number) =>
        (points[point] ?? []).map((value) => `${value.parameter} = ${value.value}`).join(', ');

    const terminals = $derived(result.data.type === 's_matrix' ? result.data.terminals : []);
    let row = $state(0);
    let column = $state(0);

    const unit = $derived(store.details?.units.frequency ?? 'GHz');
    let loaded = $state.raw<{ x: Float64Array; series: PlotSeries[]; skipped: number } | null>(
        null
    );
    let error = $state<string | null>(null);

    $effect(() => {
        const entries = peers;
        const [i, j] = [row, column];
        const scale = frequencyScale[unit];
        loaded = null;
        error = null;
        let current = true;
        Promise.all(
            entries.map(async (entry) => {
                const data = entry.data;
                if (data.type !== 's_matrix' && data.type !== 'spectrum') return null;
                const [frequencies, values]: NpyArray[] = await Promise.all([
                    loadArray(job.id, entry.output, data.frequencies),
                    loadArray(job.id, entry.output, data.values)
                ]);
                const count = frequencies.shape[0] ?? 0;
                // Values are [frequency, …]: one element of each frequency's block.
                const block = values.shape.slice(1).reduce((size, n) => size * n, 1);
                const n = data.type === 's_matrix' ? data.terminals.length : 1;
                const offset = data.type === 's_matrix' ? i * n + j : 0;
                return {
                    point: entry.point!,
                    x: scaled(frequencies, scale),
                    y: complexPart(values, 'db', offset, count, block)
                };
            })
        )
            .then((curves) => {
                if (!current) return;
                const found = curves.filter((curve) => curve != null);
                if (!found.length) return;
                const x = found[0].x;
                const alike = found.filter((curve) => curve.x.length === x.length);
                loaded = {
                    x,
                    series: alike.map((curve) => ({ label: label(curve.point), values: curve.y })),
                    skipped: found.length - alike.length
                };
            })
            .catch((failure) => {
                if (current) error = errorMessage(failure);
            });
        return () => {
            current = false;
        };
    });
</script>

{#if peers.length > 1 && (result.data.type === 's_matrix' || result.data.type === 'spectrum')}
    <section class="grid gap-2 px-5 pb-5">
        <div class="flex flex-wrap items-center gap-3">
            <h3 class="eyebrow">Every point</h3>
            {#if terminals.length > 1}
                <label class="flex items-center gap-1 text-xs">
                    <span class="text-muted">S</span>
                    <select class="control" bind:value={row} aria-label="Row">
                        {#each terminals as terminal, index (index)}
                            <option value={index}>{terminalLabel(store.details, terminal)}</option>
                        {/each}
                    </select>
                    <span class="text-muted">from</span>
                    <select class="control" bind:value={column} aria-label="Column">
                        {#each terminals as terminal, index (index)}
                            <option value={index}>{terminalLabel(store.details, terminal)}</option>
                        {/each}
                    </select>
                </label>
            {/if}
        </div>
        {#if error}
            <p class="text-danger text-xs">{error}</p>
        {:else if loaded}
            <Plot
                x={loaded.x}
                series={loaded.series}
                xLabel="f / {frequencyUnits[unit]}"
                yLabel="|{result.data.type === 's_matrix' ? 'S' : 'value'}| / dB" />
            {#if loaded.skipped}
                <p class="text-faint text-xs">
                    {loaded.skipped} points left out: their frequencies differ from the first's.
                </p>
            {/if}
        {:else}
            <p class="text-muted text-xs">Loading…</p>
        {/if}
    </section>
{/if}
