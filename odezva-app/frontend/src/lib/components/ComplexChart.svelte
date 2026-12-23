<script lang="ts" module>
    import { formatImpedance } from '$lib/impedance';
    import type { ComplexSeries, ComplexView } from '$lib/complexViews';

    export interface ComplexCurve {
        label: string;
        values: ComplexSeries;
        /** A reflection coefficient, which VSWR and impedance apply to. */
        reflection?: boolean;
        /** The impedance a reflection is referred to, Ω: complex for power waves. */
        /** What a reflection is referred to; a series for a load that changes with frequency. */
        reference?: number | { re: number; im: number } | ComplexSeries;
        /** The reference's name, for one that changes with frequency. */
        referenceLabel?: string;
        dash?: boolean;
    }

    /** An optimization goal's target, drawn over its band in its view. */
    export interface GoalMark {
        label: string;
        view: ComplexView;
        /** Display frequency units; absent, every frequency. */
        start?: number;
        end?: number;
        target: number;
    }
</script>

<script lang="ts">
    import type { Snippet } from 'svelte';
    import type { NpyArray } from '$lib/api/npy';
    import { impedance, isPlane, realView, viewLabels } from '$lib/complexViews';
    import { scaled } from '$lib/results';
    import { ui } from '$lib/state/ui.svelte';
    import { formatNumber } from '$lib/units';
    import ComplexPlane from './ComplexPlane.svelte';
    import Plot, { type PlotBand, type PlotSeries } from './Plot.svelte';
    import Help from './Help.svelte';

    let {
        title,
        kind,
        initial,
        frequencies,
        curves,
        unit,
        views,
        frequencyScale,
        frequencyUnit,
        timeScale,
        timeUnit,
        band = null,
        xLabel = null,
        goals = [],
        controls,
        help
    }: {
        title: string;
        /** The kind of chart, such as `spectrum`: each remembers its view. */
        kind: string;
        /** The view shown until another is chosen; by default the first. */
        initial?: ComplexView;
        /** Hz, one per value. */
        frequencies: NpyArray;
        curves: ComplexCurve[];
        /** The SI unit of the values. */
        unit: string;
        /** The views offered, the first the default. */
        views: ComplexView[];
        frequencyScale: number;
        frequencyUnit: string;
        timeScale: number;
        timeUnit: string;
        /** The project's frequencies of interest, in display units. */
        band?: { start: number; end: number } | null;
        xLabel?: string | null;
        /** Optimization goals that can be shown over the curves. */
        goals?: GoalMark[];
        /** More controls for the header, such as which curves to show. */
        controls?: Snippet;
        /** Help icons beside the title, explaining the chart. */
        help?: Snippet;
    } = $props();

    const remembered = $derived(ui.complexView(kind) as ComplexView | null);
    const view = $derived<ComplexView>(
        remembered && views.includes(remembered) ? remembered : (initial ?? views[0])
    );

    const x = $derived(scaled(frequencies, frequencyScale));
    const reflections = $derived(curves.filter((curve) => curve.reflection));

    const GOAL_COLOR = 'rgb(230 140 30)';

    /** Off until asked for, then on for every chart. */
    const showGoals = $derived(ui.cardOpen('goal-marks', true));
    // Placed markers, kept across views.
    let markers = $state<number[]>([]);

    const goalSeries = $derived<PlotSeries[]>(
        showGoals
            ? goals
                  .filter((goal) => goal.view === view)
                  .map((goal): PlotSeries => {
                      const inside = (f: number) =>
                          f >= (goal.start ?? -Infinity) && f <= (goal.end ?? Infinity);
                      const values = Array.from(x, (f) => (inside(f) ? goal.target : Number.NaN));
                      if (values.filter((value) => !Number.isNaN(value)).length >= 2) {
                          return {
                              label: goal.label,
                              color: GOAL_COLOR,
                              dash: true,
                              guide: true,
                              values
                          };
                      }
                      // Narrower than the samples, such as one frequency: a
                      // marker at the nearest.
                      const at = ((goal.start ?? 0) + (goal.end ?? goal.start ?? 0)) / 2;
                      let nearest = 0;
                      for (let index = 1; index < x.length; index++) {
                          if (Math.abs(x[index] - at) < Math.abs(x[nearest] - at)) nearest = index;
                      }
                      return {
                          label: goal.label,
                          color: GOAL_COLOR,
                          markers: true,
                          guide: true,
                          values: Array.from(x, (_, index) =>
                              index === nearest ? goal.target : Number.NaN
                          )
                      };
                  })
            : []
    );

    const curveSeries = $derived.by((): PlotSeries[] => {
        switch (view) {
            case 'polar':
            case 'smith':
                return [];
            case 'reim':
                return curves.flatMap(({ label, values }) => [
                    { label: `Re ${label}`, values: values.re },
                    { label: `Im ${label}`, values: values.im, dash: true }
                ]);
            case 'impedance':
                return reflections.flatMap(({ label, values, reference }) => {
                    const z = impedance(values, reference ?? 50);
                    return [
                        { label: `Re Z (${label})`, values: z.re },
                        { label: `Im Z (${label})`, values: z.im, dash: true }
                    ];
                });
            case 'group_delay':
                return curves.map(({ label, values, dash }) => ({
                    label,
                    dash,
                    values: realView(view, values, frequencies.data).map(
                        (value) => value / timeScale
                    )
                }));
            case 'vswr':
                return reflections.map(({ label, values, dash }) => ({
                    label,
                    dash,
                    values: realView(view, values, frequencies.data)
                }));
            default:
                return curves.map(({ label, values, dash }) => ({
                    label,
                    dash,
                    values: realView(view, values, frequencies.data)
                }));
        }
    });

    const series = $derived([...curveSeries, ...goalSeries]);

    const yLabel = $derived.by(() => {
        const plain = unit || '1';
        switch (view) {
            case 'db':
                return `dB re 1 ${unit}`.trim();
            case 'phase':
            case 'unwrapped':
                return '°';
            case 'group_delay':
                return timeUnit;
            case 'vswr':
                return 'VSWR';
            case 'impedance':
                return 'Ω';
            default:
                return plain;
        }
    });

    // Scaling: automatic, or ranges typed in, per view.
    type Ranges = { x: [number, number]; y: [number, number]; radius: number };
    let manual = $state<Partial<Record<ComplexView, Ranges>>>({});
    const ranges = $derived(manual[view] ?? null);

    /** The data's own ranges, to start manual scaling from. */
    function fitted(): Ranges {
        let low = Infinity;
        let high = -Infinity;
        for (const { values } of series) {
            for (let i = 0; i < values.length; i++) {
                const value = values[i];
                if (Number.isFinite(value)) {
                    low = Math.min(low, value);
                    high = Math.max(high, value);
                }
            }
        }
        let radius = 0;
        for (const { values } of curves) {
            values.re.forEach((re, i) => {
                const magnitude = Math.hypot(re, values.im[i]);
                if (Number.isFinite(magnitude)) radius = Math.max(radius, magnitude);
            });
        }
        return {
            x: tidy(x[0] ?? 0, x[x.length - 1] ?? 1, false),
            y: Number.isFinite(low) ? tidy(low, high, true) : [0, 1],
            radius: Number((radius || 1).toPrecision(4))
        };
    }

    /** `[low, high]` rounded for typing, padded by 5 % if `pad`, and never
     * collapsed to one value. */
    function tidy(low: number, high: number, pad: boolean): [number, number] {
        const margin = (high - low) * 0.05 || Math.abs(high) * 0.01 || 1;
        if (pad || !(high > low)) [low, high] = [low - margin, high + margin];
        for (let digits = 4; digits < 16; digits++) {
            const range: [number, number] = [
                Number(low.toPrecision(digits)),
                Number(high.toPrecision(digits))
            ];
            if (range[1] > range[0]) return range;
        }
        return [low, high];
    }

    function setAuto(auto: boolean) {
        if (auto) {
            const { [view]: _dropped, ...rest } = manual;
            void _dropped;
            manual = rest;
        } else {
            manual = { ...manual, [view]: fitted() };
        }
    }

    function setRange(axis: 'x' | 'y', end: 0 | 1, text: string) {
        const value = Number(text);
        if (!ranges || text.trim() === '' || !Number.isFinite(value)) return;
        const next: [number, number] = [...ranges[axis]];
        next[end] = value;
        manual = { ...manual, [view]: { ...ranges, [axis]: next } };
    }

    function setRadius(text: string) {
        const value = Number(text);
        if (!ranges || !(value > 0)) return;
        manual = { ...manual, [view]: { ...ranges, radius: value } };
    }

    const bands = $derived<PlotBand[]>(
        band
            ? [{ ...band, color: 'rgb(127 127 127 / 0.12)', label: 'frequencies of interest' }]
            : []
    );

    const scalable = $derived(view !== 'smith');
</script>

<div class="grid gap-1">
    <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
        <div class="flex items-center gap-1.5">
            <h4 class="eyebrow">{title}</h4>
            {@render help?.()}
            {#if view === 'impedance'}
                <Help title="Impedance">
                    <p>
                        Z = Z₀ (1 + S) / (1 − S), Z₀ being the impedance the reflection is referred
                        to, or for power waves against a complex Z₀, Z = (Z₀* + S Z₀) / (1 − S):
                    </p>
                    <ul>
                        {#each reflections as curve, index (index)}
                            {@const z = curve.reference ?? 50}
                            <li>
                                {curve.label}
                                {typeof z === 'number'
                                    ? `${formatNumber(z)} Ω`
                                    : typeof z.re === 'number'
                                      ? `${formatImpedance(z as { re: number; im: number })} Ω`
                                      : `${curve.referenceLabel ?? 'its load'}, at each frequency`}
                            </li>
                        {/each}
                    </ul>
                </Help>
            {/if}
        </div>
        {@render controls?.()}
        <div class="ml-auto flex items-center gap-3">
            {#if goals.length && !isPlane(view)}
                <label
                    class="text-muted flex items-center gap-1.5"
                    title="Draw the optimization goals on this view as dashed targets over their bands">
                    <input
                        type="checkbox"
                        class="accent-(--c-accent)"
                        checked={showGoals}
                        onchange={(event) =>
                            ui.setCardOpen('goal-marks', event.currentTarget.checked)} />
                    Goals
                </label>
            {/if}
            {#if scalable}
                <label
                    class="text-muted flex items-center gap-1.5"
                    title="Fit the axes to the data">
                    <input
                        type="checkbox"
                        class="accent-(--c-accent)"
                        checked={!ranges}
                        onchange={(event) => setAuto(event.currentTarget.checked)} />
                    Auto scale
                </label>
            {/if}
            <select
                class="control py-0.5 text-xs"
                aria-label="{title} view"
                value={view}
                onchange={(event) => ui.setComplexView(kind, event.currentTarget.value)}>
                {#each views as id (id)}
                    <option value={id}>{viewLabels[id]}</option>
                {/each}
            </select>
        </div>
    </div>
    {#if ranges && scalable}
        <div class="text-muted flex flex-wrap items-center gap-x-4 gap-y-1 text-xs">
            {#if view === 'polar'}
                {@render rangeInput('Radius', ranges.radius, (text) => setRadius(text))}
            {:else}
                <span class="flex items-center gap-1.5">
                    {frequencyUnit === '' ? 'x' : `f (${frequencyUnit})`}
                    {@render rangeInput('from', ranges.x[0], (text) => setRange('x', 0, text))}
                    {@render rangeInput('to', ranges.x[1], (text) => setRange('x', 1, text))}
                </span>
                <span class="flex items-center gap-1.5">
                    {yLabel}
                    {@render rangeInput('from', ranges.y[0], (text) => setRange('y', 0, text))}
                    {@render rangeInput('to', ranges.y[1], (text) => setRange('y', 1, text))}
                </span>
            {/if}
        </div>
    {/if}
    {#if isPlane(view)}
        <ComplexPlane
            curves={curves.map(({ label, values, dash }) => ({ label, values, dash }))}
            frequencies={x}
            {frequencyUnit}
            mode={view}
            radius={view === 'polar' ? (ranges?.radius ?? null) : null}
            unit={view === 'smith' ? '' : unit} />
        {#if view === 'smith' && curves.some((curve) => !curve.reflection)}
            <p class="text-muted text-xs">
                Transmissions inside the unit circle too; the circles read impedance only for
                reflections.
            </p>
        {/if}
    {:else}
        <Plot
            {x}
            {series}
            xLabel={xLabel ?? `f (${frequencyUnit})`}
            {yLabel}
            {bands}
            xRange={ranges?.x ?? null}
            yRange={ranges?.y ?? null}
            bind:markers />
        {#if (view === 'vswr' || view === 'impedance') && reflections.length < curves.length}
            <p class="text-muted text-xs">
                {viewLabels[view]} is shown for the reflections only.
            </p>
        {/if}
    {/if}
</div>

{#snippet rangeInput(label: string, value: number, commit: (text: string) => void)}
    <label class="flex items-center gap-1">
        <span class="text-faint">{label}</span>
        <input
            type="text"
            inputmode="decimal"
            class="control w-20 px-1.5 py-0.5 text-xs tabular-nums"
            {value}
            onchange={(event) => commit(event.currentTarget.value)} />
    </label>
{/snippet}
