<script lang="ts">
    import { terminalLabel } from '$lib/excitations';
    import Icon from '@iconify/svelte';
    import playIcon from '@iconify-icons/lucide/play';
    import pauseIcon from '@iconify-icons/lucide/pause';
    import type { NpyArray } from '$lib/api/npy';
    import type {
        ArrayRef,
        GridArrayRef,
        Job,
        OutputResultArrayRef
    } from '$lib/generated/runtime/models';
    import { errorMessage } from '$lib/api/fetch';
    import { constant, objectSpans } from '$lib/geometry';
    import { cssColor } from '$lib/materials';
    import { complexPart, loadArray, peak, scaled } from '$lib/results';
    import type { Parameter } from '$lib/outputs';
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
    import Plot, { type PlotBand, type PlotSeries } from './Plot.svelte';
    import SpectrumChart from './SpectrumChart.svelte';

    let {
        store,
        job,
        result,
        parameters = []
    }: {
        store: ProjectStore;
        job: Job;
        result: OutputResultArrayRef;
        /** The output's parameters in the job's snapshot. */
        parameters?: Parameter[];
    } = $props();

    const details = $derived(store.details!);
    const units = $derived({
        length: {
            scale: lengthScale[details.units.length],
            name: lengthUnits[details.units.length]
        },
        frequency: {
            scale: frequencyScale[details.units.frequency],
            name: frequencyUnits[details.units.frequency]
        },
        time: { scale: timeScale[details.units.time], name: timeUnits[details.units.time] }
    });

    /** A field result's grid arrays, named like their datasets. */
    function gridRefs(grid: GridArrayRef): { name: string; ref: ArrayRef }[] {
        if (grid.type === 'points') return [{ name: 'grid.positions', ref: grid.positions }];
        return (['x', 'y', 'z'] as const).flatMap((axis) => {
            const ref = grid[axis];
            return ref ? [{ name: `grid.${axis}`, ref }] : [];
        });
    }

    /** Every array of the result, by the name it is downloaded under. */
    const refs = $derived.by((): { name: string; ref: ArrayRef }[] => {
        const data = result.data;
        switch (data.type) {
            case 'time_signal':
                return [
                    { name: 'values', ref: data.values },
                    ...(data.spectrum
                        ? [
                              { name: 'frequencies', ref: data.spectrum.frequencies },
                              { name: 'spectrum', ref: data.spectrum.values }
                          ]
                        : [])
                ];
            case 'spectrum':
                return [
                    { name: 'frequencies', ref: data.frequencies },
                    { name: 'values', ref: data.values }
                ];
            case 'field_snapshot':
                return [
                    ...gridRefs(data.grid),
                    { name: 'x', ref: data.x },
                    { name: 'y', ref: data.y },
                    { name: 'z', ref: data.z }
                ];
            case 'field_series':
                return [
                    { name: 'times', ref: data.times },
                    ...gridRefs(data.grid),
                    { name: 'x', ref: data.x },
                    { name: 'y', ref: data.y },
                    { name: 'z', ref: data.z }
                ];
            case 's_matrix':
                return [
                    { name: 'frequencies', ref: data.frequencies },
                    { name: 'values', ref: data.values }
                ];
        }
    });

    // The arrays, fetched as .npy; raw state, since they can be large.
    let arrays = $state.raw<Record<string, NpyArray> | null>(null);
    let loadError = $state<string | null>(null);
    $effect(() => {
        const wanted = refs;
        const jobId = job.id;
        const output = result.output;
        arrays = null;
        loadError = null;
        let current = true;
        Promise.all(wanted.map(({ ref }) => loadArray(jobId, output, ref)))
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

    const fileName = $derived(
        [result.name, terminalLabel(details, result.terminal)]
            .filter(Boolean)
            .join('-')
            .replace(/[^\w.-]+/g, '_')
    );

    const frequencyBand = $derived.by(() => {
        const start = constant(details.frequencies_of_interest.start.value);
        const end = constant(details.frequencies_of_interest.end.value);
        return start != null && end != null ? { start, end } : null;
    });

    // Objects behind field plots, in display length units.
    const geometry = $derived<PlotBand[]>(
        objectSpans(details).map((span) => {
            const object = details.geometry.find((o) => o.id === span.id);
            const material = details.materials.find((m) => m.id === object?.material);
            return { start: span.start, end: span.end, color: cssColor(material?.color, 0.14) };
        })
    );

    // Field components that carry data; 1D fields have x and y, and z only
    // for the power flow.
    let component = $state<'x' | 'y' | 'z' | null>(null);
    const components = $derived.by(() => {
        if (!arrays) return [];
        return (['x', 'y', 'z'] as const).filter((c) => arrays![c] && peak(arrays![c]) > 0);
    });
    const shown = $derived(
        component && components.includes(component) ? component : (components[0] ?? 'x')
    );

    // Field series playback.
    let frame = $state(0);
    let playing = $state(false);
    $effect(() => {
        if (!playing || !arrays?.times) return;
        const count = arrays.times.data.length;
        const timer = setInterval(() => (frame = (frame + 1) % count), 60);
        return () => clearInterval(timer);
    });

    const fieldLabel = $derived(
        result.data.type === 'field_snapshot' || result.data.type === 'field_series'
            ? result.data.x.unit
            : ''
    );

    // S-matrix entries shown, as [row, column]; by default port 1 excited.
    let entries = $state<string[] | null>(null);
    let sMode = $state<'db' | 'phase'>('db');
</script>

<div class="grid gap-5">
    {#if parameters.length}
        <dl class="flex flex-wrap gap-x-6 gap-y-1 text-xs" aria-label="Parameters">
            {#each parameters as { label, value } (label)}
                <div class="flex gap-1.5">
                    <dt class="text-muted">{label}</dt>
                    <dd>{value}</dd>
                </div>
            {/each}
        </dl>
    {/if}
    {#if loadError}
        <p class="text-danger">{loadError}</p>
    {:else if !arrays}
        <p class="text-muted">Loading…</p>
    {:else if result.data.type === 'time_signal'}
        {@const data = result.data}
        {@const values = arrays.values}
        {@const x = Float64Array.from(
            { length: values.data.length },
            (_, i) => (data.start + i * data.step) / units.time.scale
        )}
        <div class="grid gap-1">
            <h4 class="eyebrow">Time signal</h4>
            <Plot
                {x}
                series={[
                    { label: `${result.name} (${data.values.unit || '1'})`, values: values.data }
                ]}
                xLabel="t ({units.time.name})"
                yLabel={data.values.unit || '1'} />
        </div>
        {#if data.spectrum && arrays.frequencies && arrays.spectrum}
            <SpectrumChart
                frequencies={arrays.frequencies}
                values={arrays.spectrum}
                unit={data.spectrum.values.unit}
                frequencyScale={units.frequency.scale}
                frequencyUnit={units.frequency.name}
                band={frequencyBand} />
        {/if}
    {:else if result.data.type === 'spectrum'}
        <SpectrumChart
            frequencies={arrays.frequencies}
            values={arrays.values}
            unit={result.data.values.unit}
            frequencyScale={units.frequency.scale}
            frequencyUnit={units.frequency.name}
            band={frequencyBand} />
    {:else if result.data.type === 'field_snapshot'}
        {@const data = result.data}
        {@const field = arrays[shown]}
        <div class="grid gap-1">
            <div class="flex items-center gap-3">
                <h4 class="eyebrow">
                    Field at {formatNumber(data.frequency / units.frequency.scale)}
                    {units.frequency.name}
                </h4>
                {@render componentPicker()}
            </div>
            <Plot
                x={scaled(arrays['grid.z'], units.length.scale)}
                series={[
                    { label: `|${shown}|`, values: complexPart(field, 'abs') },
                    { label: `Re ${shown}`, values: complexPart(field, 're'), dash: true },
                    { label: `Im ${shown}`, values: complexPart(field, 'im'), dash: true }
                ] satisfies PlotSeries[]}
                xLabel="z ({units.length.name})"
                yLabel={fieldLabel || '1'}
                bands={geometry} />
        </div>
    {:else if result.data.type === 'field_series'}
        {@const times = arrays.times}
        {@const field = arrays[shown]}
        {@const points = arrays['grid.z'].data.length}
        {@const index = Math.min(frame, times.data.length - 1)}
        {@const top = peak(field) * 1.05 || 1}
        <div class="grid gap-1">
            <div class="flex items-center gap-3">
                <h4 class="eyebrow">Field over time</h4>
                {@render componentPicker()}
            </div>
            <Plot
                x={scaled(arrays['grid.z'], units.length.scale)}
                series={[
                    {
                        label: shown,
                        values: field.data.subarray(index * points, (index + 1) * points)
                    }
                ]}
                xLabel="z ({units.length.name})"
                yLabel={fieldLabel || '1'}
                yRange={[-top, top]}
                bands={geometry} />
            <div class="flex items-center gap-3 text-xs">
                <button
                    type="button"
                    class="btn btn-secondary size-7 px-0"
                    aria-label={playing ? 'Pause' : 'Play'}
                    onclick={() => (playing = !playing)}>
                    <Icon icon={playing ? pauseIcon : playIcon} class="size-3.5" />
                </button>
                <input
                    type="range"
                    class="range flex-1"
                    style:--fill="{times.data.length > 1
                        ? (index / (times.data.length - 1)) * 100
                        : 0}%"
                    min="0"
                    max={times.data.length - 1}
                    value={index}
                    aria-label="Time"
                    oninput={(event) => {
                        playing = false;
                        frame = Number(event.currentTarget.value);
                    }} />
                <span class="w-36 text-right tabular-nums">
                    t = {formatNumber(times.data[index] / units.time.scale)}
                    {units.time.name}
                    <span class="text-faint">({index + 1}/{times.data.length})</span>
                </span>
            </div>
        </div>
    {:else if result.data.type === 's_matrix'}
        {@const data = result.data}
        {@const ports = data.terminals}
        {@const count = ports.length}
        {@const all = ports.flatMap((_, i) => ports.map((_, j) => `${i},${j}`))}
        {@const chosen = entries ?? ports.map((_, i) => `${i},0`)}
        <div class="grid gap-2">
            <div class="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs">
                <h4 class="eyebrow">S-parameters</h4>
                {#each all as key (key)}
                    {@const [i, j] = key.split(',').map(Number)}
                    <label class="inline-flex items-center gap-1">
                        <input
                            type="checkbox"
                            checked={chosen.includes(key)}
                            onchange={(event) =>
                                (entries = event.currentTarget.checked
                                    ? [...chosen, key]
                                    : chosen.filter((entry) => entry !== key))} />
                        S{i + 1}{j + 1}
                    </label>
                {/each}
                <div class="ml-auto flex gap-1" role="group" aria-label="S-parameter view">
                    {#each [['db', 'dB'], ['phase', 'Phase']] as [id, label] (id)}
                        <button
                            type="button"
                            class={[
                                'rounded-md px-2 py-0.5',
                                sMode === id
                                    ? 'bg-accent-soft text-accent'
                                    : 'text-muted hover:bg-hover'
                            ]}
                            aria-pressed={sMode === id}
                            onclick={() => (sMode = id as typeof sMode)}>
                            {label}
                        </button>
                    {/each}
                </div>
            </div>
            <Plot
                x={scaled(arrays.frequencies, units.frequency.scale)}
                series={all
                    .filter((key) => chosen.includes(key))
                    .map((key) => {
                        const [i, j] = key.split(',').map(Number);
                        return {
                            label: `S${i + 1}${j + 1}`,
                            values: complexPart(
                                arrays!.values,
                                sMode,
                                i * count + j,
                                arrays!.frequencies.data.length,
                                count * count
                            )
                        };
                    })}
                xLabel="f ({units.frequency.name})"
                yLabel={sMode === 'db' ? 'dB' : '°'}
                bands={frequencyBand
                    ? [{ ...frequencyBand, color: 'rgb(127 127 127 / 0.12)' }]
                    : []} />
            <p class="text-muted text-xs">
                {#each ports as port, index (index)}
                    <span class="mr-4">
                        {index + 1} = {terminalLabel(details, port)}
                        <span class="text-faint">
                            ({formatNumber(data.reference_impedances[index])} Ω)
                        </span>
                    </span>
                {/each}
            </p>
        </div>
    {/if}

    <DatasetDownloads job={job.id} output={result.output} arrays={refs} {fileName} />
</div>

{#snippet componentPicker()}
    <div class="ml-auto flex gap-1 text-xs" role="group" aria-label="Field component">
        {#each components as c (c)}
            <button
                type="button"
                class={[
                    'rounded-md px-2 py-0.5',
                    shown === c ? 'bg-accent-soft text-accent' : 'text-muted hover:bg-hover'
                ]}
                aria-pressed={shown === c}
                onclick={() => (component = c)}>
                {c}
            </button>
        {/each}
    </div>
{/snippet}
