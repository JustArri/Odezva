<script lang="ts">
    import type { NpyArray } from '$lib/api/npy';
    import type {
        ArrayRef,
        DiagnosticArrayArrayRef,
        DiagnosticResultArrayRef,
        Job
    } from '$lib/generated/runtime/models';
    import { errorMessage } from '$lib/api/fetch';
    import { terminalLabel } from '$lib/excitations';
    import { complexPart, loadArray, scaled, unitLabel } from '$lib/results';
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
    import DatasetDownloads from './DatasetDownloads.svelte';
    import Plot from './Plot.svelte';

    let {
        store,
        job,
        result
    }: { store: ProjectStore; job: Job; result: DiagnosticResultArrayRef } = $props();

    const details = $derived(store.details!);

    /** How values in an SI unit are shown: in the project's unit if it has one. */
    function display(unit: string): { scale: number; unit: string } {
        const units = details.units;
        switch (unit) {
            case 's':
                return { scale: timeScale[units.time], unit: timeUnits[units.time] };
            case 'm':
                return { scale: lengthScale[units.length], unit: lengthUnits[units.length] };
            case 'Hz':
                return {
                    scale: frequencyScale[units.frequency],
                    unit: frequencyUnits[units.frequency]
                };
            default:
                return { scale: 1, unit };
        }
    }

    const entries = $derived(
        Object.entries(result.arrays).map(([name, entry]) => ({
            name,
            entry: entry as DiagnosticArrayArrayRef
        }))
    );
    const refs = $derived(entries.map(({ name, entry }) => ({ name, ref: entry as ArrayRef })));
    const owner = $derived({ diagnostic: result.id });

    let arrays = $state.raw<Record<string, NpyArray> | null>(null);
    let loadError = $state<string | null>(null);
    $effect(() => {
        const wanted = refs;
        const jobId = job.id;
        const from = owner;
        arrays = null;
        loadError = null;
        let current = true;
        Promise.all(wanted.map(({ ref }) => loadArray(jobId, from, ref)))
            .then((loaded) => {
                if (current) {
                    arrays = Object.fromEntries(wanted.map(({ name }, i) => [name, loaded[i]]));
                }
            })
            .catch((error) => {
                if (current) loadError = errorMessage(error);
            });
        return () => {
            current = false;
        };
    });

    /**
     * Arrays drawn together: those along the same axes in the same unit.
     * An array whose axes are not all arrays of matching lengths is only
     * downloadable.
     */
    const plots = $derived.by(() => {
        const groups: { key: string; axes: string[]; unit: string; names: string[] }[] = [];
        for (const { name, entry } of entries) {
            const axes = entry.axes ?? [];
            if (!axes.length || axes.length > 2) continue;
            const fits = axes.every((axis, index) => {
                const reference = result.arrays[axis];
                return reference?.shape.length === 1 && reference.shape[0] === entry.shape[index];
            });
            if (!fits || entry.shape.length !== axes.length) continue;
            const key = `${axes.join(',')}|${entry.unit}`;
            const group = groups.find((candidate) => candidate.key === key);
            if (group) group.names.push(name);
            else groups.push({ key, axes, unit: entry.unit, names: [name] });
        }
        return groups;
    });

    // The sample of the first axis each two-dimensional plot shows.
    let frames = $state<Record<string, number>>({});

    function values(name: string, from = 0, count?: number): ArrayLike<number> {
        const array = arrays![name];
        if (result.arrays[name].dtype === 'complex') {
            return complexPart(array, 'abs', from, count ?? array.data.length / 2, 1);
        }
        return count == null ? array.data : array.data.subarray(from, from + count);
    }

    /** The range of every value of `names`, padded, for a steady y axis. */
    function range(names: string[]): [number, number] {
        let low = Infinity;
        let high = -Infinity;
        for (const name of names) {
            const data = values(name);
            for (let i = 0; i < data.length; i++) {
                low = Math.min(low, data[i]);
                high = Math.max(high, data[i]);
            }
        }
        if (!Number.isFinite(low)) return [0, 1];
        const pad = (high - low) * 0.05 || Math.abs(high) * 0.05 || 1;
        return [low - pad, high + pad];
    }

    const fileName = $derived(
        [job.setup_name, result.id, terminalLabel(details, result.terminal)]
            .filter(Boolean)
            .join('-')
            .replace(/[^\w.-]+/g, '_')
    );
</script>

<div class="grid gap-5">
    {#if Object.keys(result.values).length}
        <div class="grid gap-1">
            <h4 class="eyebrow">Values</h4>
            <dl class="grid grid-cols-[max-content_1fr] gap-x-6 gap-y-0.5 text-xs">
                {#each Object.entries(result.values) as [name, value] (name)}
                    <dt class="text-muted font-mono">{name}</dt>
                    <dd class="tabular-nums">
                        {#if typeof value === 'string'}
                            {value}
                        {:else}
                            {@const shown = display(value.unit)}
                            {formatNumber(value.value / shown.scale)}
                            <span class="text-faint">{shown.unit}</span>
                        {/if}
                    </dd>
                {/each}
            </dl>
        </div>
    {/if}

    {#if loadError}
        <p class="text-danger">{loadError}</p>
    {:else if !arrays}
        {#if entries.length}<p class="text-muted">Loading…</p>{/if}
    {:else}
        {#each plots as group (group.key)}
            {@const along = display(result.arrays[group.axes.at(-1)!].unit)}
            {@const x = scaled(arrays[group.axes.at(-1)!], along.scale)}
            <div class="grid gap-1">
                <h4 class="eyebrow">{group.names.join(', ')}</h4>
                {#if group.axes.length === 1}
                    <Plot
                        {x}
                        series={group.names.map((name) => ({
                            label: result.arrays[name].dtype === 'complex' ? `|${name}|` : name,
                            values: values(name)
                        }))}
                        xLabel="{group.axes[0]} ({unitLabel(along.unit)})"
                        yLabel={unitLabel(group.unit)} />
                {:else}
                    {@const first = arrays[group.axes[0]]}
                    {@const firstUnit = display(result.arrays[group.axes[0]].unit)}
                    {@const count = first.data.length}
                    {@const width = x.length}
                    {@const index = Math.min(frames[group.key] ?? 0, count - 1)}
                    <Plot
                        {x}
                        series={group.names.map((name) => ({
                            label: name,
                            values: values(name, index * width, width)
                        }))}
                        xLabel="{group.axes[1]} ({unitLabel(along.unit)})"
                        yLabel={unitLabel(group.unit)}
                        yRange={range(group.names)} />
                    <div class="flex items-center gap-3 text-xs">
                        <input
                            type="range"
                            class="range flex-1"
                            style:--fill="{count > 1 ? (index / (count - 1)) * 100 : 0}%"
                            min="0"
                            max={count - 1}
                            value={index}
                            aria-label={group.axes[0]}
                            oninput={(event) =>
                                (frames = {
                                    ...frames,
                                    [group.key]: Number(event.currentTarget.value)
                                })} />
                        <span class="w-36 text-right tabular-nums">
                            {group.axes[0]} = {formatNumber(first.data[index] / firstUnit.scale)}
                            {firstUnit.unit}
                            <span class="text-faint">({index + 1}/{count})</span>
                        </span>
                    </div>
                {/if}
            </div>
        {/each}
    {/if}

    {#if refs.length}
        <DatasetDownloads job={job.id} output={owner} arrays={refs} {fileName} />
    {/if}
</div>
